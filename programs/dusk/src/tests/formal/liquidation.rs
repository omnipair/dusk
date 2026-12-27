use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::liquidation -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn liquidation() {
    let mut v = Vectors::new("liquidation");
    for _ in 0..2_000 * v.scale {
        let amount = v.int(128);
        vector!(v, "close_factor", [amount], liquidation_close_factor_cap(amount) => out => [out]);
        let (repaid, cap) = (v.small(64), v.small(64));
        let near = v.near(u128::from(repaid) * 3 / 100, 0.5) as u64;
        for cap in [cap, near] {
            vector!(v, "liquidation_fee", [repaid, cap], liquidation_fee(repaid, cap) => out => [out]);
        }
        let health = |v: &mut Vectors| {
            let value = v.small(64);
            let (free, near) = (v.small(64), v.near(value.into(), 0.3).min(u64::MAX.into()) as u64);
            LiquidationHealth {
                collateral_value: value,
                debt: v.pick(&[free, near, near, value]),
                maintenance_bps: v.rng.gen_range(0..=3_000),
            }
        };
        let (before, after) = (health(&mut v), health(&mut v));
        let fields = [before.collateral_value, before.debt, u64::from(before.maintenance_bps)];
        vector!(v, "eligible", [fields[0], fields[1], fields[2]], before.eligible()? => out => [u8::from(out)]);
        vector!(v, "distress", [fields[0], fields[1], fields[2]], before.distress_progress_bps()? => out => [out]);
        vector!(v, "liquidation_rates", [fields[0], fields[1], fields[2]],
            before.rates()? => out => [out.buyer_discount_bps, out.emergency_reward_bps]);
        // A partial fill moves both sides; the same rate is kept.
        let scaled = LiquidationHealth {
            collateral_value: before.collateral_value / 2 + v.small(4),
            debt: before.debt / 2 + v.small(4),
            maintenance_bps: before.maintenance_bps,
        };
        for after in [after, scaled] {
            vector!(v, "improves",
                [fields[0], fields[1], fields[2], after.collateral_value, after.debt, u64::from(after.maintenance_bps)],
                before.improves(after)? => out => [u8::from(out)]);
        }
        collateral_debit(&mut v);
        let (principal, interest, recovery) = (v.small(62), v.small(62), v.small(64));
        let debt = principal + interest;
        let near = v.near(debt.into(), 0.4) as u64;
        for recovery in [recovery, near] {
            vector!(v, "loss_allocation", [principal, debt, recovery],
                LiquidationLossAllocation::quote(principal, debt, recovery)?
                    => out => [out.principal_repaid, out.interest_paid, out.principal_written_off,
                        out.interest_canceled, out.surplus]);
        }
    }
}

/// The collateral a flash liquidation releases, for every pair of decimals.
fn collateral_debit(v: &mut Vectors) {
    use crate::{constants::PRICE_SCALE, state::Market, transitions::LeverageCollateralFee};
    let (debt_decimals, collateral_decimals) = (v.rng.gen_range(0..=18_u8), v.rng.gen_range(0..=18_u8));
    let mut market = Market {
        version: crate::constants::MARKET_LAYOUT_VERSION,
        ..Market::default()
    };
    market.base_side.asset_decimals = debt_decimals;
    market.quote_side.asset_decimals = collateral_decimals;
    let (repaid, fee) = (v.small(63), v.small(40));
    let discount = v.rng.gen_range(0..=1_000_u16);
    let (usual, free) = (v.near(PRICE_SCALE, 20.0), v.int(128));
    let price = v.pick(&[usual, usual, free]);
    let input = [
        repaid.into(),
        fee.into(),
        discount.into(),
        price,
        debt_decimals.into(),
        collateral_decimals.into(),
    ];
    let untaxed = LeverageCollateralFee::default();
    vector!(v, "debit", [input[0], input[1], input[2], input[3], input[4], input[5]],
        market.flash_collateral_debit_at_price(MarketAsset::Base, repaid, fee, discount, untaxed, price)?
            => out => [out]);
}
