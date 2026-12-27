use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal_divergence -- --ignored`: the divergence rate and the
/// binary search of `capped_divergence_outward_raw`, with the rate recorded at the
/// returned displacement and the next one. Compared with `Dusk.Curve.Divergence` by
/// `formal/lean/DifferentialNew.lean`.
#[test]
#[ignore = "writes vectors for formal/lean/DifferentialNew.lean"]
fn divergence() {
    let mut v = Vectors::new("divergence");
    for _ in 0..2_000 * v.scale {
        let center = v.small(64).max(1);
        let (c40, c64) = (v.small(40).max(1), v.small(64).max(1));
        let coefficient = v.pick(&[1, NAD, 10 * NAD, c40, c64]);
        let bps = v.pick(&[1_u16, 10, 100, 500, 1_000, 2_500]);
        let cap = match fee_share_cap_to_marginal_rate_nad(bps) {
            Ok(cap) => {
                let random = v.small(63);
                v.pick(&[cap, random, 0, u64::MAX - 1])
            }
            Err(_) => continue,
        };
        let line = v.line("capped_outward", &[center, coefficient, cap], || {
            capped_divergence_outward_raw(center, coefficient, cap).map(|r| vec![r.to_string()])
        });
        let _ = line;
        let Ok(r) = std::panic::catch_unwind(|| capped_divergence_outward_raw(center, coefficient, cap)) else {
            continue;
        };
        let Ok(r) = r else { continue };
        for outward in [r, r.saturating_add(1), r / 2, v.small(64)] {
            if outward > u64::MAX - center {
                continue;
            }
            vector!(v, "divergence_rate", [center, outward, coefficient],
                uncapped_divergence_marginal_rate_raw_nad(center, outward, coefficient)? => rate => [rate]);
        }
    }
}
