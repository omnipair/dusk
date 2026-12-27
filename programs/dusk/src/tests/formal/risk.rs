use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::risk -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn risk() {
    let mut v = Vectors::new("risk");
    for _ in 0..2_000 * v.scale {
        averages(&mut v);
        ratios(&mut v);
    }
}

fn averages(v: &mut Vectors) {
    let (last, elapsed, half_life) = (v.small(40), v.small(40), v.small(40));
    let current = last + elapsed;
    vector!(v, "ema_decay", [last, current, half_life], ema_decay_nad(last, current, half_life) => out => [out]);

    // Slots and half-lives within a few of each other, so the average moves.
    let half_life = 200 * (1 + v.small(20));
    let current = last + v.small(20);
    let previous = v.int(128);
    let (far, close) = (v.int(128), v.near(previous, 0.1));
    for input in [far, close] {
        vector!(v, "ema", [previous, input, last as u128, current as u128, half_life as u128],
            ema_u128(previous, input, last, current, half_life) => out => [out]);
        let (previous, input) = (previous >> 1, input >> 1);
        let half = NAD as i32 / 2;
        let remainder = v.rng.gen_range(-half..half);
        let alpha = ema_decay_nad(last, current, half_life);
        let free = v.rng.gen_range(0..=NAD);
        for alpha in [alpha, free] {
            v.line(
                "price_ema",
                &[previous as i128, remainder as i128, input as i128, alpha as i128],
                || {
                    let (value, remainder) = price_ema((previous, remainder), input, alpha);
                    Ok(vec![value.to_string(), remainder.to_string()])
                },
            );
        }
    }
}

fn ratios(v: &mut Vectors) {
    let (value, debt) = (v.int(128), v.int(128));
    let close = v.near(value, 3.0);
    for debt in [debt, close] {
        vector!(v, "health", [value, debt], health_bps(value, debt)? => out => [out]);
        vector!(v, "utilization", [value, debt], utilization_bps(value, debt)? => out => [out]);
    }
    let (repaid, total) = (v.small(64), v.int(68));
    let whole = u128::from(repaid);
    let principal = total - v.int(64).min(total);
    for total in [total, whole] {
        vector!(v, "interest_split", [whole, total, principal],
            realized_interest_split(repaid, total, principal)? => (p, i) => [p, i]);
    }
}
