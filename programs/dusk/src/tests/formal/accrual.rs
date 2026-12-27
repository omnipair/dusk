use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::accrual -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn accrual() {
    use crate::constants::{BPS_DENOMINATOR, MS_PER_YEAR, NAD};
    let mut v = Vectors::new("accrual");
    let one = u128::from(NAD);
    let denominator = one * u128::from(MS_PER_YEAR) * u128::from(BPS_DENOMINATOR);
    for _ in 0..3_000 * v.scale {
        let (usual, coarse) = (one + v.int(30), one + v.int(70));
        let index = v.pick(&[usual, coarse]);
        let remainder = v.int(88) % denominator;
        // Rates from the floor to far above, over a slot to years.
        let (rate, elapsed) = (v.near(one / 20, 6.0), v.near(200_000, 12.0));
        let free = v.int(127);
        let growth = v.pick(&[rate * elapsed, rate * elapsed, free]);
        let shares = [v.int(64), v.int(60), v.pick(&[0, 1, u128::from(u32::MAX)])];
        let mut market = Market::default();
        market.protocol_interest_markup_bps = v.rng.gen_range(0..=10_000);
        market.debt.base_borrow_index_nad = index;
        market.debt.base_borrow_index_remainder = remainder;
        market.debt.fixed_base_shares = shares[0];
        market.debt.isolated_base_shares = shares[1];
        market.quote_hlp_vault.debt_shares = shares[2];
        let markup = u128::from(market.protocol_interest_markup_bps);
        v.line(
            "accrue_index",
            &[index, remainder, shares[0], shares[1], shares[2], growth, markup],
            || {
                Ok(
                    match market.bounded_accrual_index(crate::state::MarketAsset::Base, growth)? {
                        Some((next, rest, debt)) => {
                            [next, rest, debt[0], debt[1], debt[2]].map(|n| n.to_string()).to_vec()
                        }
                        None => vec!["none".into()],
                    },
                )
            },
        );
        whole_step(&mut v, false);
        whole_step(&mut v, true);

        // New debt around a quarter of what a `u64` holds.
        let quarter = u128::from(u64::MAX / 4);
        let [fixed, isolated, vault] = [0, 1, 2].map(|_| {
            let edge = quarter * one / index + v.int(3);
            let around = v.near(edge, 0.1);
            v.pick(&[0, edge, edge.saturating_sub(3), around])
        });
        market.debt.fixed_base_shares = fixed;
        market.debt.isolated_base_shares = isolated;
        market.quote_hlp_vault.debt_shares = vault;
        vector!(v, "debt_domain", [index, fixed, isolated, vault],
            market.check_borrow_debt_domain(crate::state::MarketAsset::Base, &market.debt)? => _ => [1]);
    }
}

/// `accrue_side`: the rate, the index, the protocol's index and the interest
/// credited, from one slot to the next. With `crowded` debt close to the
/// limit of `u64` the program accrues only the slots that fit, which such
/// lines give as their first output.
fn whole_step(v: &mut Vectors, crowded: bool) {
    use crate::{constants::NAD, math::borrow_controller::RiskRateInput, state::MarketAsset::Base};
    let one = u128::from(NAD);
    let mut market = Market::default();
    market.base_side.shares.srlp_supply = 1 << 40;
    market.protocol_interest_markup_bps = v.rng.gen_range(0..=10_000);
    let markup = market.protocol_interest_markup_bps;
    let (usual, coarse) = (one + v.int(30), one + v.int(50));
    let index = v.pick(&[usual, coarse]);
    let remainder = v.int(80);
    let mut shares = [v.int(55), v.int(50), v.int(50)];
    if crowded {
        for bucket in &mut shares {
            let debt = u128::from(u64::MAX - v.small(63));
            *bucket = v.pick(&[0, *bucket, debt * one / index]);
        }
        if shares == [0; 3] {
            return;
        }
    }
    let debt = shares.map(|shares| (shares * index / one) as u64);
    market.debt.base_borrow_index_nad = index;
    market.debt.base_borrow_index_remainder = remainder;
    [
        market.debt.fixed_base_shares,
        market.debt.isolated_base_shares,
        market.quote_hlp_vault.debt_shares,
    ] = shares;
    [
        market.debt.fixed_base_principal,
        market.debt.isolated_base_principal,
        market.quote_hlp_vault.debt_principal,
    ] = debt;
    market.base_side.reserves.live_reserve = u128::from(debt[0]) + u128::from(debt[1]);
    let (free, floor) = (v.int(66), v.near(one / 20, 5.0));
    let previous = v.pick(&[free, floor, floor]).min(u64::MAX.into());
    let fraction = v.small(29);
    market.debt.base_borrow_apr_nad = previous;
    market.debt.base_borrow_apr_fraction_e18 = fraction;
    let ledger = &mut market.base_side.fees.ledger;
    ledger.protocol_borrow_index_q64 = v.int(90);
    ledger.protocol_index_fraction_q64 = v.small(64);
    ledger.protocol_fraction_q64 = v.small(64);
    let before = *ledger;
    let irm = market.config.irm;
    let near_band = v.near(irm.upper_signal_nad.into(), 1.0);
    let signal = v.pick(&[None, Some(0), Some(near_band), Some(near_band), Some(1 << 60)]);
    let utilization_bps = v.rng.gen_range(0..=10_000);
    let slots = v.near(20_000, 9.0) as u64;
    let input = [
        irm.lower_signal_nad.into(),
        irm.upper_signal_nad.into(),
        irm.lower_utilization_bps.into(),
        irm.upper_utilization_bps.into(),
        irm.half_life_ms.into(),
        previous * one + u128::from(fraction),
        signal.is_some().into(),
        signal.unwrap_or(0),
        utilization_bps.into(),
        slots.into(),
        markup.into(),
        index,
        remainder,
        shares[0],
        shares[1],
        shares[2],
        before.protocol_borrow_index_q64,
        before.protocol_index_fraction_q64.into(),
        before.protocol_fraction_q64.into(),
    ];
    let live = market.base_side.reserves.live_reserve;
    let rate = RiskRateInput {
        signal_nad: signal,
        utilization_bps,
    };
    let result = accrue_side::<false>(&mut market, Base, slots, rate);
    if !crowded && result.is_ok() && market.debt.base_last_accrual_slot != slots {
        return;
    }
    let name = if crowded { "accrue_part" } else { "accrue_side" };
    v.line(name, &input, || {
        result?;
        let after = market.base_side.fees.ledger;
        let out = [
            market.debt.base_last_accrual_slot.into(),
            market.debt.base_borrow_index_nad,
            market.debt.base_borrow_index_remainder,
            market.debt.base_borrow_apr_nad,
            market.debt.base_borrow_apr_fraction_e18.into(),
            after.protocol_borrow_index_q64,
            after.protocol_index_fraction_q64.into(),
            after.public_recognized,
            after.funding_recognized,
            after.protocol_unpaid,
            after.credited,
            after.protocol_fraction_q64.into(),
            market.base_side.reserves.live_reserve - live,
        ];
        Ok(out[usize::from(!crowded)..].iter().map(u128::to_string).collect())
    });
}
