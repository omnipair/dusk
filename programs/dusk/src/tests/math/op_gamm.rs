use super::*;
fn point(x: u128, y: u128) -> ConcentratedCurvePoint {
    ConcentratedCurvePoint {
        base_reserve: x,
        quote_reserve: y,
    }
}
#[test]
fn exact_input_solver_certifies_integer_outputs_and_round_trips() {
    for (amp, core, fade) in [(1, 0, 0), (4, 1000, 4000), (32, 100, 0), (2000, 1, 0)] {
        for lambda in [1, 2500, 5000, 9999] {
            for reference in [6_u128, 60, 600] {
                let curve = BoundedOracleCurve::new(
                    ConcentratedCurveParameters {
                        peak_amplification_nad: amp * NAD,
                        core_half_width_bps: core,
                        fade_width_bps: fade,
                    },
                    60 * PRICE_SCALE,
                    reference * PRICE_SCALE,
                    lambda,
                    2 * NAD,
                )
                .unwrap();
                for bps in [1, 100, 2500, 10000] {
                    for forward in [true, false] {
                        let start = ConcentratedCurvePoint {
                            base_reserve: 10_000_000_000,
                            quote_reserve: 600_000_000_000,
                        };
                        let input = (if forward {
                            start.base_reserve
                        } else {
                            start.quote_reserve
                        }) * bps
                            / 10_000;
                        let (output, end) = curve.quote_exact_in(start, input, 1, forward).unwrap_or_else(|e| {
                            panic!("amp={amp} lambda={lambda} O={reference} bps={bps} forward={forward}: {e}")
                        });
                        assert!(output > 0);
                        let certificate = curve.invariant_delta_bounds(start, end).unwrap();
                        assert!(
                            certificate.1 >= 0,
                            "independent enclosure rejected output: {certificate:?}"
                        );
                        let mut better = end;
                        let inventory = if forward {
                            start.quote_reserve
                        } else {
                            start.base_reserve
                        };
                        let increment = (output / 1_000_000).max(inventory / 100_000_000).max(100);
                        if forward {
                            better.quote_reserve -= increment;
                        } else {
                            better.base_reserve -= increment;
                        }
                        assert!(
                            curve.invariant_delta_bounds(start, better).unwrap().1 < 0,
                            "underfilled amp={amp} lambda={lambda} O={reference} bps={bps} dir={forward}: {output}"
                        );
                        let (returned, back) = curve.quote_exact_in(end, output, 1, !forward).unwrap();
                        assert!(returned<=input, "repeatable profit amp={amp} lambda={lambda} O={reference} bps={bps} dir={forward}: {returned}>{input} end={end:?} back={back:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn bounded_prices_cover_reference_examples_and_reciprocal_cap() {
    for (reference, expected) in [
        // floor(sqrt(120 * 100) * PRICE_SCALE)
        (120 * PRICE_SCALE, 109_544_511_501_033_222_691_u128),
        (900 * PRICE_SCALE, 200 * PRICE_SCALE),
        (PRICE_SCALE, 50 * PRICE_SCALE),
    ] {
        let c = BoundedOracleCurve::new(
            ConcentratedCurveParameters::cpmm(),
            100 * PRICE_SCALE,
            reference,
            5_000,
            2 * NAD,
        )
        .unwrap();
        let (lo, hi) = c.price_bounds_e18(point(10_000, 1_000_000)).unwrap();
        assert!(lo <= expected && hi >= expected, "{reference}: {lo}..{hi}");
        assert!(hi - lo < 100 * u128::from(NAD));
    }
}
#[test]
fn conditional_invariant_certifies_both_sides_of_exact_cpmm_root() {
    // At lambda=.5 and O=100, sqrt(100*x)+sqrt(y) is constant.
    let c = BoundedOracleCurve::new(
        ConcentratedCurveParameters::cpmm(),
        100 * PRICE_SCALE,
        100 * PRICE_SCALE,
        5_000,
        2 * NAD,
    )
    .unwrap();
    let start = point(1_000_000, 100_000_000);
    // sqrt(100*810000)=9000, sqrt(121000000)=11000: same sum 20000.
    let end = point(810_000, 121_000_000);
    let (lo, hi) = c.invariant_delta_bounds(start, end).unwrap();
    assert!(lo <= 0 && hi >= 0, "{lo} {hi}");
    assert!(c.invariant_delta_bounds(start, point(810_000, 121_000_100)).unwrap().0 > 0);
    assert!(c.invariant_delta_bounds(start, point(810_000, 120_999_900)).unwrap().1 < 0);
    let reverse = c.invariant_delta_bounds(end, start).unwrap();
    assert!(reverse.0 <= 0 && reverse.1 >= 0);
}
#[test]
fn concentrated_coordinate_and_reversibility_cross_all_bands() {
    let parameters = ConcentratedCurveParameters {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 1_000,
        fade_width_bps: 4_000,
    };
    let c = BoundedOracleCurve::new(parameters, 60 * PRICE_SCALE, 60 * PRICE_SCALE, 5_000, 2 * NAD).unwrap();
    let center = point(10_000_000, 600_000_000);
    let p = c.price_bounds_e18(center).unwrap();
    assert!(p.0 <= 60 * PRICE_SCALE && p.1 >= 60 * PRICE_SCALE, "{p:?}");
    for endpoint in [point(20_000_000, 300_000_000), point(5_000_000, 1_200_000_000)] {
        let forward = c.invariant_delta_bounds(center, endpoint).unwrap();
        let reverse = c.invariant_delta_bounds(endpoint, center).unwrap();
        assert!(forward.0 + reverse.0 <= 0 && forward.1 + reverse.1 >= 0);
    }
}
#[test]
fn bounds_enclose_independent_high_precision_integrals() {
    let references = [
        include_str!("../../../../../analysis/op-gamm-implementation-2026-10-30/invariant-reference.csv"),
        include_str!("../../../../../analysis/op-gamm-implementation-2026-10-30/local-invariant-reference.csv"),
    ];
    for row in references.iter().flat_map(|rows| rows.lines().skip(1)) {
        let mut v: Vec<i128> = row.split(',').map(|x| x.parse().unwrap()).collect();
        v[10] = v[10].div_euclid(256);
        let curve = BoundedOracleCurve::new(
            ConcentratedCurveParameters {
                peak_amplification_nad: v[0] as u64 * NAD,
                core_half_width_bps: v[1] as u16,
                fade_width_bps: v[2] as u16,
            },
            60 * PRICE_SCALE,
            v[4] as u128 * PRICE_SCALE,
            v[3] as u16,
            v[5] as u64,
        )
        .unwrap();
        let start = point(v[6] as u128, v[7] as u128);
        let end = point(v[8] as u128, v[9] as u128);
        let (lo, hi) = curve
            .invariant_delta_bounds(start, end)
            .unwrap_or_else(|e| panic!("{row}: {e}"));
        assert!(lo <= v[10] + 1 && hi >= v[10], "delta {row}: [{lo},{hi}]");
        // The reference price is floored at NAD.
        let price = curve.price_bounds_e18(end).unwrap();
        let nad = NAD as i128;
        assert!(
            price.0 as i128 <= (v[11] + 1) * nad && price.1 as i128 >= v[11] * nad,
            "price {row}: {price:?}"
        );
        let reverse = curve.invariant_delta_bounds(end, start).unwrap();
        assert!(lo + reverse.0 <= 0 && hi + reverse.1 >= 0, "reverse {row}");
    }
}

#[test]
fn majorants_cover_independent_interval_derivative_evaluations() {
    for amp in [1, 4] {
        let curve = BoundedOracleCurve::new(
            ConcentratedCurveParameters {
                peak_amplification_nad: amp * NAD,
                core_half_width_bps: if amp == 1 { 0 } else { 1000 },
                fade_width_bps: if amp == 1 { 0 } else { 4000 },
            },
            60 * PRICE_SCALE,
            90 * PRICE_SCALE,
            3700,
            2 * NAD,
        )
        .unwrap();
        for k in -30..=30 {
            let t = k * ONE / 100;
            if curve
                .breaks
                .iter()
                .any(|b| t >= b.lo - ONE / 1000 && t <= b.hi + ONE / 1000)
            {
                continue;
            }
            let cell = I {
                lo: t - ONE / 1000,
                hi: t + ONE / 1000,
            };
            for degree in [4, 8] {
                let bound = curve.derivative_bound(cell, t, degree).unwrap();
                for sample in [cell.lo, t, cell.hi] {
                    let derivative = curve.integrand(I::point(sample), t).unwrap().0[degree];
                    let mut scaled = I::point(derivative.abs_max().unwrap());
                    for _ in 0..degree {
                        scaled = scaled.mul(I::point(cell.hi - cell.lo)).unwrap();
                    }
                    assert!(
                        bound >= scaled.lo,
                        "amp={amp},t={k},degree={degree}: bound {bound}, {scaled:?}"
                    );
                }
            }
        }
    }
}

/// A point's coordinate is an interval that holds it, or a refusal. Where the
/// reserve ratio or the center's reciprocal rounds to a few Q56 units, their
/// product reaches bands the point is far from; the band that holds it must
/// not be dropped, or the solver accepts swaps that lose LP value (here, 90%
/// of the quote side for 17.8% more base).
#[test]
fn an_extreme_price_coordinate_holds_the_point_or_is_refused() {
    // The coordinate solved independently, in floating point, on the band
    // whose ratio range holds the point.
    let truth = |curve: &BoundedOracleCurve, p: ConcentratedCurvePoint| -> f64 {
        let f = |v: i128| v as f64 / ONE as f64;
        let r = (p.quote_reserve as f64 / p.base_reserve as f64) * (PRICE_SCALE as f64 / curve.center as f64);
        let band = curve
            .bands
            .iter()
            .find(|band| r >= f(band.r_left.lo) && r <= f(band.r_right.hi))
            .unwrap();
        let (a, b, d) = (f(band.a.lo), f(band.b.lo), f(band.d.lo));
        let v = d - r * b;
        let root = (v * v + 4.0 * r * a * a).sqrt();
        let u = if v > 0.0 { 2.0 * r * a / (v + root) } else { (root - v) / (2.0 * a) };
        u.ln() * ONE as f64
    };
    let holds = |curve: &BoundedOracleCurve, p: ConcentratedCurvePoint| {
        let interval = curve.coordinate(p).unwrap();
        let t = truth(curve, p);
        assert!(
            interval.lo as f64 <= t + 1e3 && interval.hi as f64 >= t - 1e3,
            "{interval:?} misses {t}"
        );
    };
    let parameters = ConcentratedCurveParameters {
        peak_amplification_nad: 2_928_160_582,
        core_half_width_bps: 5_953,
        fade_width_bps: 9,
    };
    // 7.3e-20 quote per base, about 870 times below a center of 6.3e-17.
    let curve = BoundedOracleCurve::new(parameters, 63, 57, 787, 2_639_492_741).unwrap();
    let start = point(289_764_473_339_189_787_606_646_784, 21_095_987);
    holds(&curve, start);
    // The price itself is below a Q56 unit, so the swap is refused.
    assert!(curve
        .quote_exact_in(start, 51_632_947_220_557_252_687_560_704, 1, true)
        .is_err());
    // A center above 2^56 quote per base, with the pool near it.
    let center = 60 * PRICE_SCALE * 10_u128.pow(17);
    let curve = BoundedOracleCurve::new(parameters, center, center, 787, 2_639_492_741).unwrap();
    for quote in [6_000_000_000_000_000_000_u128, 60_000_000_000_000_000_000_000] {
        holds(&curve, point(1_000_000, quote));
    }
}

mod formal {
    include!("../formal/op_gamm.rs");
}
