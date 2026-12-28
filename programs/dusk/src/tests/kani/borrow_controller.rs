// Kani proof harnesses for `math/borrow_controller.rs`.
use super::*;
use crate::{
    constants::MS_PER_DAY,
    kani_stubs::{dusk_proof, error_from_code, ok, value},
};

/// Any half-life `RiskRateConfig::validate` admits.
fn any_half_life() -> u64 {
    let half_life: u64 = kani::any();
    kani::assume((MS_PER_DAY / 2..=30 * MS_PER_DAY).contains(&half_life));
    half_life
}

/// Any result of `evolve`, per `rate_evolution_moves_one_way`.
fn any_evolution(start: u128, _: u64, _: u64, rising: bool) -> Result<u128> {
    if rising && kani::any() {
        return Err(error_from_code(ErrorCode::MarketMathOverflow));
    }
    let end: u128 = kani::any();
    kani::assume(if rising { end >= start } else { end <= start });
    Ok(end)
}

/// `fractional_factor`, a rate factor from one up to two. The Lean theorem
/// `growthFactor_bounds` proves the range for every elapsed time.
fn any_factor(_: u64, _: u64) -> Result<u128> {
    let factor: u128 = kani::any();
    kani::assume((RATE_SCALE..2 * RATE_SCALE).contains(&factor));
    Ok(factor)
}

/// `mul_div_rem_u128` of a value equal to the denominator, which is exactly the
/// numerator. The assertion fails if a caller passes anything else.
fn equal_ratio(value: u128, numerator: u128, denominator: u128) -> Result<(u128, u128)> {
    assert!(value == denominator && denominator > 0);
    Ok((numerator, 0))
}

/// Any crossing time, or a failure to find one.
fn any_crossing(_: u128, _: u128, _: u64, _: u64) -> Result<u64> {
    if kani::any() {
        return Err(error_from_code(ErrorCode::MarketMathOverflow));
    }
    Ok(kani::any())
}

dusk_proof! {
    /// Rate evolution never panics for any rate, elapsed time and admitted
    /// half-life. A rising rate never falls, a falling rate never rises, and
    /// only a rising one can fail, by leaving u128.
    #[kani::stub(fractional_factor, any_factor)]
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn rate_evolution_moves_one_way() {
        let (start, rising): (u128, bool) = (kani::any(), kani::any());
        match value(evolve(start, kani::any(), any_half_life(), rising)) {
            Some(end) => {
                assert!(if rising { end >= start } else { end <= start });
                kani::cover!(rising && end > start);
                kani::cover!(!rising && end > 0 && end < start);
            }
            None => assert!(rising),
        }
    }
}

dusk_proof! {
    /// Accruing one interval never panics for any configuration, stored rate,
    /// signal and elapsed time, whatever the evolution and crossing helpers
    /// return within their contracts. No elapsed time keeps the stored rate.
    #[kani::stub(evolve, any_evolution)]
    #[kani::stub(half_life_crossing_ms, any_crossing)]
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn rate_accrual_never_panics() {
        let config = RiskRateConfig {
            lower_signal_nad: kani::any(),
            upper_signal_nad: kani::any(),
            lower_utilization_bps: kani::any(),
            upper_utilization_bps: kani::any(),
            half_life_ms: kani::any(),
            initial_apr_nad: kani::any(),
        };
        let input = RiskRateInput {
            signal_nad: if kani::any() { Some(kani::any()) } else { None },
            utilization_bps: kani::any(),
        };
        let (previous, elapsed): (u128, u64) = (kani::any(), kani::any());
        if let Some(accrual) = value(accrue_risk_rate(&config, previous, input, elapsed)) {
            assert!(elapsed != 0 || accrual.end_apr_e18 == previous);
            kani::cover!(elapsed > 0 && accrual.end_apr_e18 > previous);
            kani::cover!(elapsed > 0 && accrual.end_apr_e18 < previous);
        }
    }
}

dusk_proof! {
    /// The coverage signal never panics and fails only for a utilization above
    /// 100%. Full utilization reads as zero coverage. Any u128 values.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn coverage_signal_never_panics() {
        let (junior, debt, utilization): (u128, u128, u64) = (kani::any(), kani::any(), kani::any());
        match value(coverage_signal_nad(junior, debt, utilization)) {
            None => assert!(utilization > u64::from(BPS_DENOMINATOR)),
            Some(None) => assert!(debt == 0),
            Some(Some(signal)) => assert!(utilization < u64::from(BPS_DENOMINATOR) || signal == 0),
        }
    }
}

dusk_proof! {
    /// Doubling a rate takes exactly one half-life per doubling. Any positive
    /// starting rate whose doublings stay within u128.
    #[kani::unwind(33)]
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, equal_ratio)]
    fn half_life_crossing_counts_whole_doublings() {
        let (low, doublings): (u128, u32) = (kani::any(), kani::any());
        kani::assume(low > 0 && doublings <= low.leading_zeros());
        let half_life = any_half_life();
        assert!(ok(half_life_crossing_ms(low << doublings, low, half_life, u64::MAX)) == u64::from(doublings) * half_life);
    }
}
