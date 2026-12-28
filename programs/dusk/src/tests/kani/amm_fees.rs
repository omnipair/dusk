// Kani proof harnesses for `transitions/amm/fees.rs`.
use super::*;
use crate::{
    kani_stubs::{dusk_proof, ok, value},
    state::{MAX_AMM_FEE_COEFFICIENT_NAD, MAX_AMM_VOLATILITY_NAD},
};

/// Any marginal rate, for the harness that proves the threshold search ends
/// whatever the rate function returns.
fn any_rate(_: u64, _: u64, _: u64) -> Result<u64> {
    Ok(kani::any())
}

/// Any outward distance: the search has no error path.
fn any_outward(_: u64, _: u64, _: u64) -> Result<u64> {
    Ok(kani::any())
}

/// Any potential, saturated or not.
fn any_potential(_: u64, _: u64, _: u64) -> Result<(u128, bool)> {
    Ok((kani::any(), kani::any()))
}

dusk_proof! {
    /// A dynamic fee rate never fails and stays below 100% for any u128 signal
    /// and any u64 coefficient.
    fn asymptotic_rate_is_always_below_one() {
        let (signal, coefficient): (u128, u64) = (kani::any(), kani::any());
        let rate = ok(asymptotic_scaled_rate_nad(signal, coefficient));
        assert!(rate < NAD);
        assert!(rate == 0 || (signal > 0 && coefficient > 0));
        kani::cover!(rate > 0 && rate < NAD - 1);
    }
}

dusk_proof! {
    /// The marginal rate behind a fee share cap never fails for an admitted cap
    /// and is at most 100%. Every u16 cap.
    fn fee_share_cap_rate_is_at_most_one() {
        let cap: u16 = kani::any();
        match value(fee_share_cap_to_marginal_rate_nad(cap)) {
            Some(rate) => assert!(cap <= MAX_PARAMETER_FEE_BPS && rate <= NAD && (rate > 0) == (cap > 0)),
            None => assert!(cap > MAX_PARAMETER_FEE_BPS),
        }
    }
}

dusk_proof! {
    /// The volatility accumulator never exceeds its cap and never panics, for
    /// any prices and caps. With admitted caps and a decayed accumulator up to
    /// the largest cap, it cannot fail for prices of at least one billionth.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn volatility_after_success_stays_capped() {
        let (decayed, shock_cap, cap): (u64, u64, u64) = (kani::any(), kani::any(), kani::any());
        let (start, end): (u128, u128) = (kani::any(), kani::any());
        let floor = u128::from(NAD);
        match value(volatility_after_success_nad(decayed, start, end, shock_cap, cap)) {
            Some(next) => {
                assert!(next <= cap);
                assert!(next >= decayed.min(cap));
                kani::cover!(start != end && next > decayed);
            }
            None => assert!(
                shock_cap > cap
                    || start < floor
                    || end < floor
                    || decayed > MAX_AMM_VOLATILITY_NAD
                    || cap > MAX_AMM_VOLATILITY_NAD
            ),
        }
    }
}

dusk_proof! {
    /// Volatility decay never panics for any inputs. For an admitted
    /// accumulator it fails only for a clock that runs backwards or more than
    /// 2^64 ms of elapsed time.
    #[kani::stub(crate::math::arithmetic::taylor_exp, crate::kani_stubs::taylor_exp_contract)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn volatility_decay_never_panics() {
        let (accumulator, half_life): (u64, u64) = (kani::any(), kani::any());
        let (last, now): (u64, u64) = (kani::any(), kani::any());
        if value(decay_volatility_nad(accumulator, last, now, half_life)).is_none() {
            assert!(
                accumulator > MAX_AMM_VOLATILITY_NAD
                    || now < last
                    || (now - last).checked_mul(TARGET_MS_PER_SLOT).is_none()
            );
        }
    }
}

dusk_proof! {
    /// Volatility only decays. Accumulators below 2^10 billionths, any clock
    /// and half-life.
    #[kani::stub(crate::math::arithmetic::taylor_exp, crate::kani_stubs::taylor_exp_contract)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn volatility_decay_never_grows() {
        let accumulator: u64 = kani::any();
        kani::assume(accumulator < 1 << 10);
        let (now, half_life): (u32, u64) = (kani::any(), kani::any());
        let decayed = ok(decay_volatility_nad(accumulator, 0, now.into(), half_life));
        assert!(decayed <= accumulator);
        kani::cover!(decayed > 0 && decayed < accumulator);
    }
}

dusk_proof! {
    /// The quoted rate always exists while the fee is below the total. Totals
    /// below 2^10.
    fn effective_rate_exists_below_the_total() {
        let (amount, total): (u16, u16) = (kani::any(), kani::any());
        kani::assume(total < 1 << 10 && amount < total);
        ok(effective_rate_floor_nad(amount.into(), total.into()));
    }
}

dusk_proof! {
    /// The quoted rate never panics and is below 100% whenever it is returned.
    /// Any u64 amounts.
    fn effective_rate_never_panics() {
        if let Some(rate) = value(effective_rate_floor_nad(kani::any(), kani::any())) {
            assert!(rate < NAD);
        }
    }
}

dusk_proof! {
    /// The base fee never fails for an admitted rate and never takes more than
    /// half the input. Any u64 input.
    fn base_fee_never_exceeds_half_the_input() {
        let (gross, bps): (u64, u16) = (kani::any(), kani::any());
        match value(base_fee_amount_ceil(gross, bps)) {
            Some(fee) => assert!(bps <= BPS_DENOMINATOR && fee <= gross / 2),
            None => assert!(bps > BPS_DENOMINATOR),
        }
    }
}

dusk_proof! {
    /// A fee budget is at most the input it is a share of. Inputs below 2^24.
    fn gross_fee_budget_is_at_most_the_input() {
        let (gross, bps): (u32, u16) = (kani::any(), kani::any());
        kani::assume(gross < 1 << 24 && bps <= BPS_DENOMINATOR);
        assert!(ok(gross_fee_budget_floor(gross.into(), bps)) <= gross.into());
    }
}

dusk_proof! {
    /// The marginal divergence rate never panics and never fails for any
    /// nonzero center reserve, any distance and any coefficient.
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn divergence_marginal_rate_never_fails() {
        let (center, outward, coefficient): (u64, u64, u64) = (kani::any(), kani::any(), kani::any());
        kani::assume(center > 0);
        ok(uncapped_divergence_marginal_rate_raw_nad(center, outward, coefficient));
    }
}

dusk_proof! {
    /// The divergence potential never panics and never fails for any nonzero
    /// center reserve whose endpoint fits u64, at any admitted coefficient.
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn divergence_potential_never_fails() {
        let (center, outward, coefficient): (u64, u64, u64) = (kani::any(), kani::any(), kani::any());
        kani::assume(center > 0 && center.checked_add(outward).is_some() && coefficient <= MAX_AMM_FEE_COEFFICIENT_NAD);
        ok(uncapped_divergence_state_potential_raw_saturating(outward, center, coefficient));
    }
}

dusk_proof! {
    /// Preparing the capped potential never fails, keeps the threshold inside
    /// the reachable range, and the potential then never fails for any
    /// reachable distance. The threshold search is abstracted: its loop halves
    /// a range of 2^48 fractions, so it runs 48 times, and Z3 proves its result
    /// (`capped_divergence_outward_raw` in formal/z3/widths.py). Any center,
    /// coefficient and cap, whatever rate and potential the uncapped curve
    /// returns.
    #[kani::stub(uncapped_divergence_marginal_rate_raw_nad, any_rate)]
    #[kani::stub(uncapped_divergence_state_potential_raw_saturating, any_potential)]
    #[kani::stub(capped_divergence_outward_raw, any_outward)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn divergence_threshold_preparation_never_fails() {
        let (center, coefficient, cap): (u64, u64, u64) = (kani::any(), kani::any(), kani::any());
        kani::assume(center > 0);
        let potential = ok(PreparedDivergenceStatePotential::new(center, coefficient, cap));
        assert!(potential.huber_threshold_outward_raw <= u64::MAX - center);
        let outward: u64 = kani::any();
        kani::assume(outward <= u64::MAX - center);
        ok(potential.state_potential(outward));
    }
}
