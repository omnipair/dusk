use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::margin -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn margin() {
    let mut v = Vectors::new("margin");
    for _ in 0..3_000 * v.scale {
        let mut boundaries: [u16; 2] = std::array::from_fn(|_| v.rng.gen_range(0..=10_000));
        let mut rates: [u16; 3] = std::array::from_fn(|_| v.rng.gen_range(0..=9_000));
        // Mostly ordered terms, some the program must refuse.
        if v.rng.gen_ratio(9, 10) {
            boundaries.sort_unstable();
            rates.sort_unstable();
        }
        let reference = v.small(64);
        let mut terms = LeverageMarginTerms {
            reference_collateral: reference,
            maintenance_boundaries_bps: boundaries,
            maintenance_rates_bps: rates,
            entry_buffer_bps: v.rng.gen_range(0..=1_000),
            admission_equity_collateral_nad: 0,
        };
        if v.rng.gen_ratio(1, 4) && reference > 0 {
            terms = LeverageMarginTerms::at_entry(reference).unwrap();
        }
        let (free, near) = (
            v.small(64),
            v.near(u128::from(reference) / 10, 3.0).min(u64::MAX.into()) as u64,
        );
        let collateral = v.pick(&[free, near, near]);
        let (any, usual) = (v.int(128), v.near(u128::from(collateral) * u128::from(NAD) / 5, 2.0));
        terms.admission_equity_collateral_nad = v.pick(&[any, usual, usual]);
        let [a, b] = terms.maintenance_boundaries_bps;
        let [low, middle, high] = terms.maintenance_rates_bps;
        let input = [
            reference,
            a.into(),
            b.into(),
            low.into(),
            middle.into(),
            high.into(),
            terms.entry_buffer_bps.into(),
        ];
        let input = input.map(u128::from);
        let with = |rest: &[u128]| [&input[..], rest].concat();
        let one = with(&[collateral.into()]);
        v.line("weighted", &one, || {
            Ok(vec![terms.weighted_maintenance(collateral)?.to_string()])
        });
        v.line("maintenance", &one, || {
            Ok(vec![terms.maintenance_bps(collateral)?.to_string()])
        });
        v.line("own_equity", &one, || {
            Ok(vec![terms.own_initial_equity_nad(collateral)?.to_string()])
        });
        v.line(
            "initial",
            &with(&[collateral.into(), terms.admission_equity_collateral_nad]),
            || Ok(vec![terms.initial_bps(collateral)?.to_string()]),
        );
        vector!(v, "crowding", [collateral, reference],
            leverage_crowding_rate_nad(collateral, reference)? => out => [out]);
        vector!(v, "equity_potential", [collateral, reference],
            leverage_equity_potential(collateral, reference)? => out => [out]);
        let (small, large) = (v.int(64), v.int(128));
        let divisor = v.pick(&[small, large]);
        vector!(v, "ceil_div", [any, divisor],
            ceil_div(any, divisor).ok_or(ErrorCode::MarketMathOverflow)? => out => [out]);
    }
}
