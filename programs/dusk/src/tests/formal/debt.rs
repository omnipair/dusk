use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::debt -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn debt() {
    let mut v = Vectors::new("debt");
    let one = NAD as u128;
    for _ in 0..3_000 * v.scale {
        let (usual, coarse, free) = (one + v.int(30), one + v.int(60), v.int(100));
        let index = v.pick(&[usual, coarse, free]);
        let (amount, shares) = (v.small(64), v.int(128));
        vector!(v, "debt_to_shares", [u128::from(amount), index], Debt::debt_to_shares(amount, index)? => out => [out]);
        vector!(v, "shares_to_debt", [shares, index], Debt::shares_to_debt(shares, index)? => out => [out]);

        let position = v.int(64);
        let aggregate = position + v.int(64);
        let owed = position.saturating_mul(index) / one;
        let maximum = v.near(owed / 2, 1.0).min(u64::MAX.into()) as u64;
        for maximum in [maximum, v.small(8), owed.min(u64::MAX.into()) as u64] {
            vector!(v, "repayment", [position, aggregate, index, u128::from(maximum)],
                Debt::repayment_for_max(position, aggregate, index, maximum)?
                    => out => [out.shares_to_burn, out.cash_repaid as u128, out.position_debt_reduced as u128,
                        out.remaining_position_debt as u128]);
        }
        let burned = v.near(aggregate / 2, 1.0);
        vector!(v, "debt_reduction", [aggregate, burned, index],
            Debt::aggregate_debt_reduction_for_shares(aggregate, burned, index)? => out => [out]);
    }
}
