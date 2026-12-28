// Vectors for `math/op_gamm.rs`. Compared with `Dusk/Oracle` by
// `formal/lean/Differential.lean`.
use super::super::*;

include!("vectors.rs");

fn interval(value: I) -> [String; 2] {
    [value.lo.to_string(), value.hi.to_string()]
}

impl Vectors {
    fn parameters(&mut self) -> ConcentratedCurveParameters {
        if self.rng.gen_bool(0.15) {
            return ConcentratedCurveParameters {
                peak_amplification_nad: NAD,
                core_half_width_bps: 0,
                fade_width_bps: 0,
            };
        }
        loop {
            let core = self.small(16).clamp(1, u64::from(u16::MAX)) as u16;
            let fade = if self.rng.gen_bool(0.35) {
                0
            } else {
                self.small(16).clamp(1, u64::from(u16::MAX)) as u16
            };
            let excess = self.int(41) as u64;
            let mut parameters = ConcentratedCurveParameters {
                peak_amplification_nad: NAD + excess.max(1),
                core_half_width_bps: core,
                fade_width_bps: fade,
            };
            let limit = crate::state::MAX_AMM_AMPLIFICATION_NAD;
            if parameters.validate(limit).is_ok() {
                return parameters;
            }
            // Otherwise the largest amplification these widths can carry.
            let (mut low, mut high) = (NAD + 1, limit);
            while low < high {
                parameters.peak_amplification_nad = low + (high - low).div_ceil(2);
                if parameters.validate(limit).is_ok() {
                    low = parameters.peak_amplification_nad;
                } else {
                    high = parameters.peak_amplification_nad - 1;
                }
            }
            parameters.peak_amplification_nad = low;
            if parameters.validate(limit).is_ok() {
                return parameters;
            }
        }
    }

    fn curve(&mut self) -> Option<BoundedOracleCurve> {
        let parameters = self.parameters();
        let center = self.int(100).max(1);
        let spread = self.pick(&[0.0, 1e-6, 0.01, 0.3, 3.0, 12.0]);
        let reference = self.near(center, spread).max(1);
        let lambda = match self.rng.gen_range(0..6) {
            0 => 1,
            1 => 9_999,
            2 => 5_000,
            _ => self.rng.gen_range(1..10_000),
        };
        let extra = match self.rng.gen_range(0..4) {
            0 => 1,
            1 => NAD / 50,
            2 => NAD,
            _ => self.small(40).max(1),
        };
        self.configured(parameters, center, reference, lambda, NAD + extra)
    }

    /// Records everything `reconfigure` stores.
    fn configured(
        &mut self,
        parameters: ConcentratedCurveParameters,
        center: u128,
        reference: u128,
        lambda: u16,
        cap: u64,
    ) -> Option<BoundedOracleCurve> {
        let (tail, concentrated) = parameters.liquidity_shares_nad().unwrap();
        let (core, outer) = parameters.sqrt_widths_nad().unwrap();
        let highs = if parameters.is_cpmm() {
            vec![]
        } else if parameters.fade_width_bps == 0 {
            vec![core]
        } else {
            vec![core, outer]
        };
        let mut input = vec![
            tail,
            concentrated,
            reference,
            center,
            u128::from(lambda),
            u128::from(cap),
        ];
        input.extend(&highs);
        let mut made = None;
        self.line("curve", &input, || {
            let curve = BoundedOracleCurve::new(parameters, center, reference, lambda, cap)?;
            let mut out = vec![];
            let ends = &curve.breaks[curve.breaks.len() - 2..];
            for value in [
                curve.lambda,
                curve.log_reference,
                curve.log_cap,
                ends[0],
                ends[1],
                curve.max_h,
            ] {
                out.extend(interval(value));
            }
            for layer in &curve.layers {
                for value in [layer.weight, layer.lower, layer.upper, layer.log_lower, layer.log_upper] {
                    out.extend(interval(value));
                }
            }
            for band in &curve.bands {
                for value in [band.left, band.right, band.r_left, band.r_right, band.a, band.b, band.d] {
                    out.extend(interval(value));
                }
            }
            made = Some(curve);
            Ok(out)
        });
        made
    }

    fn reserves(&mut self, curve: &BoundedOracleCurve) -> ConcentratedCurvePoint {
        let base = self.int(90).max(1);
        let level = mul_div_u128(base, curve.center, PRICE_SCALE).unwrap_or(1).max(1);
        let spread = self.pick(&[1e-6, 0.01, 0.5, 5.0, 40.0]);
        ConcentratedCurvePoint {
            base_reserve: base,
            quote_reserve: self.near(level, spread).clamp(1, 1 << 100),
        }
    }

    /// Reserves whose computed coordinate is centred within three units of
    /// `2^-56` of a break, where the choice of a band is least certain.
    fn aimed(&mut self, curve: &BoundedOracleCurve) -> Option<ConcentratedCurvePoint> {
        let cut = self.pick(&curve.breaks);
        let target = self.pick(&[cut.lo, cut.hi]) + self.rng.gen_range(-3..=3);
        let base = 1 << self.rng.gen_range(66..80);
        let at = |quote: u128| ConcentratedCurvePoint {
            base_reserve: base,
            quote_reserve: quote,
        };
        let middle = |quote: u128| {
            let t = curve.coordinate_uncached(at(quote)).ok()?;
            Some(t.lo + (t.hi - t.lo) / 2)
        };
        let (mut low, mut high) = (1_u128, 1_u128 << 120);
        // Points off the band table have no coordinate; stay inside it.
        let level = mul_div_u128(base, curve.center, PRICE_SCALE).ok()?.max(1);
        low = low.max(level >> 40);
        high = high.min(level.checked_shl(40)?.max(2));
        while low < high {
            let quote = low + (high - low) / 2;
            if middle(quote)? < target {
                low = quote + 1;
            } else {
                high = quote;
            }
        }
        Some(at(low))
    }

    fn moved(&mut self, curve: &BoundedOracleCurve, start: ConcentratedCurvePoint) -> ConcentratedCurvePoint {
        if self.rng.gen_bool(0.2) {
            if let Some(point) = self.aimed(curve) {
                return point;
            }
        }
        if self.rng.gen_bool(0.2) {
            let step = self.int(20);
            return ConcentratedCurvePoint {
                base_reserve: start.base_reserve + step,
                quote_reserve: start.quote_reserve.saturating_sub(self.int(20)).max(1),
            };
        }
        let spread = self.pick(&[1e-7, 1e-4, 2e-3, 0.05, 0.7, 4.0]);
        ConcentratedCurvePoint {
            base_reserve: self.near(start.base_reserve, spread).max(1),
            quote_reserve: self.near(start.quote_reserve, spread).max(1),
        }
    }
}

/// The marks read at a point, and the point at a price. The last runs on an
/// empty cell cache of its own, so the lines around it keep theirs.
fn marks(v: &mut Vectors, curve: &BoundedOracleCurve, at: ConcentratedCurvePoint) {
    let (x, y) = (at.base_reserve, at.quote_reserve);
    let mut spot = None;
    v.line("mark", &[x, y], || {
        let (low, high) = curve.price_bounds_e18(at)?;
        let middle = curve.spot_price_e18(at)?;
        spot = Some(middle);
        Ok([low, high, middle].map(|price| price.to_string()).to_vec())
    });
    let spread = v.pick(&[1e-4, 0.05, 1.0, 10.0]);
    let reference = v.near(curve.center, spread).max(1);
    v.line("past_mark", &[x, y, reference], || {
        Ok(vec![curve.historical_mark_nad(at, reference)?.to_string()])
    });
    let price = v.near(spot.unwrap_or(curve.center), spread);
    let cells = curve.integrals.take();
    v.line("point_at", &[x, y, price], || {
        let point = curve.invariant_point_at_price_e18(at, price)?;
        Ok(vec![point.base_reserve.to_string(), point.quote_reserve.to_string()])
    });
    curve.integrals.replace(cells);
}

/// A trade through the solver without vaults. Its inputs end with every output the solver tried, in
/// order, so the model can repeat the walk. It runs on an empty cell cache of its own, like `point_at`.
fn solve(v: &mut Vectors, curve: &BoundedOracleCurve, start: ConcentratedCurvePoint) {
    let base_in = v.rng.gen::<bool>();
    let (reserve, inventory) = if base_in {
        (start.base_reserve, start.quote_reserve)
    } else {
        (start.quote_reserve, start.base_reserve)
    };
    let size = v.pick(&[1_000_000, 10_000, 100, 10, 1]);
    let input = v.near(reserve / size, 1.0).max(1);
    let quantum = v.pick(&[1, 1, 1_000, 1_000_000]);
    let required = v.pick(&[0, 0, 0, 5, 1 << 20]);
    let end = |output: u128| {
        let (taken, paid) = if base_in { (input, output) } else { (output, input) };
        if base_in {
            ConcentratedCurvePoint {
                base_reserve: start.base_reserve + taken,
                quote_reserve: start.quote_reserve - paid,
            }
        } else {
            ConcentratedCurvePoint {
                base_reserve: start.base_reserve - taken,
                quote_reserve: start.quote_reserve + paid,
            }
        }
    };
    let cells = curve.integrals.take();
    let mut tried = vec![];
    let result = curve.solve_output(start, input, quantum, base_in, inventory, required, |output| {
        tried.push(output);
        Ok(end(output))
    });
    curve.integrals.replace(cells);
    let mut line = vec![
        start.base_reserve,
        start.quote_reserve,
        input,
        base_in.into(),
        required as u128,
        quantum,
    ];
    line.extend(tried);
    v.line("solve", &line, || {
        let (output, end, slack) = result?;
        Ok(vec![
            output.to_string(),
            end.base_reserve.to_string(),
            end.quote_reserve.to_string(),
            slack.to_string(),
        ])
    });
}

/// Lines depend on order: `delta` reuses the cells that earlier `delta` lines
/// left behind, as the program does within one instruction.
#[test]
#[ignore = "writes vectors for formal/lean"]
fn oracle_curve() {
    let mut v = Vectors::new("op_gamm");
    for _ in 0..200 * v.scale {
        let Some(curve) = v.curve() else { continue };
        let mut anchor = v.reserves(&curve);
        for _ in 0..8 {
            let input = [anchor.base_reserve, anchor.quote_reserve];
            let mut found = None;
            v.line("coordinate", &input, || {
                let t = curve.coordinate_uncached(anchor)?;
                found = Some(t);
                Ok(interval(t).to_vec())
            });
            if let Some(t) = found {
                let input = [t.lo, t.hi];
                v.line("price", &input, || Ok(interval(curve.price_at_coordinate(t)?).to_vec()));
                v.line("primitive", &input, || {
                    Ok(interval(curve.native_primitive_uncached(t)?).to_vec())
                });
                // One cell by itself, with the closed form where there is one.
                let left = t.lo;
                let right = left + (v.int(58) as i128).max(1);
                let order = v.pick(&[4, 6, 10, 12]);
                v.line("taylor", &[left, right, order as i128], || {
                    let (value, cell) = curve.taylor_cell(left, right, order)?;
                    let mut out = interval(value).to_vec();
                    out.push(cell.error_density.to_string());
                    for k in 0..=order {
                        out.extend(interval(cell.q[k]));
                    }
                    Ok(out)
                });
                v.line("analytic", &[left, right], || {
                    Ok(curve
                        .analytic_residual(left, right)?
                        .map_or(vec!["none".into()], |value| interval(value).to_vec()))
                });
            }
            marks(&mut v, &curve, anchor);
            solve(&mut v, &curve, anchor);
            let end = v.moved(&curve, anchor);
            let input = [
                anchor.base_reserve,
                anchor.quote_reserve,
                end.base_reserve,
                end.quote_reserve,
            ];
            let accepted = v.line("delta", &input, || {
                let (low, high) = curve.invariant_delta_bounds(anchor, end)?;
                Ok(vec![low.to_string(), high.to_string()])
            });
            if !accepted {
                break;
            }
            anchor = end;
        }
    }
}
