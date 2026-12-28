// Kani proof harnesses for the curve ramp in `state/operator.rs`.
use super::*;
use crate::{
    kani_stubs::{dusk_proof, value},
    state::ConcentratedCurveParameters,
};

/// Every valid or invalid verdict on the interpolated curve.
fn any_verdict(_: ConcentratedCurveParameters, _: u64) -> Result<()> {
    if kani::any() {
        return Err(crate::kani_stubs::error_from_code(ErrorCode::InvalidMarketConfig));
    }
    Ok(())
}

/// Any square-root widths: both at least one, the outer at least the core.
fn any_widths(_: ConcentratedCurveParameters) -> Result<(u128, u128)> {
    let (core, outer): (u64, u64) = (kani::any(), kani::any());
    kani::assume(core >= NAD && outer >= core);
    Ok((core.into(), outer.into()))
}

dusk_proof! {
    /// A ramp is exactly its start curve up to the start slot and exactly its
    /// target from the end slot on. It fails there only when inactive or when
    /// its slots are out of order. Any ramp.
    #[kani::stub(ConcentratedCurveParameters::validate, any_verdict)]
    #[kani::stub(ConcentratedCurveParameters::sqrt_widths_nad, any_widths)]
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn ramp_meets_both_announced_curves() {
        let curve = || ConcentratedCurveParameters {
            peak_amplification_nad: kani::any(),
            core_half_width_bps: kani::any(),
            fade_width_bps: kani::any(),
        };
        let ramp = ConcentrationRamp {
            active: kani::any(),
            start: curve(),
            target: curve(),
            start_slot: kani::any(),
            end_slot: kani::any(),
            last_attempt_slot: kani::any(),
        };
        let slot: u64 = kani::any();
        kani::assume(slot <= ramp.start_slot || slot >= ramp.end_slot);
        match value(ramp.candidate(slot)) {
            None => assert!(!ramp.active || ramp.end_slot <= ramp.start_slot),
            Some(candidate) => assert!(candidate == if slot >= ramp.end_slot { ramp.target } else { ramp.start }),
        }
    }
}

dusk_proof! {
    /// Between the two, the candidate never panics and never exceeds the larger
    /// of the announced curves, whatever the curve validation answers. Endpoint
    /// amplifications are whole multiples below 2^4 and widths below 2^4; the
    /// ramp spans up to 2^4 steps of one two-hundredth of a day.
    #[kani::stub(ConcentratedCurveParameters::validate, any_verdict)]
    #[kani::stub(ConcentratedCurveParameters::sqrt_widths_nad, any_widths)]
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn ramp_candidate_stays_between_its_endpoints() {
        let endpoint = || {
            let (times, core, fade): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
            kani::assume(times >= 1 && times < 1 << 4 && core < 1 << 4 && fade < 1 << 4);
            ConcentratedCurveParameters {
                peak_amplification_nad: u64::from(times) * NAD,
                core_half_width_bps: core.into(),
                fade_width_bps: fade.into(),
            }
        };
        let (start_slot, steps, elapsed): (u32, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(elapsed > 0 && elapsed < steps && steps < 1 << 4);
        let (start_slot, step) = (u64::from(start_slot), MAX_CONCENTRATION_RAMP_STEP_SLOTS);
        let ramp = ConcentrationRamp {
            active: true,
            start: endpoint(),
            target: endpoint(),
            start_slot,
            end_slot: start_slot + u64::from(steps) * step,
            last_attempt_slot: 0,
        };
        if let Some(curve) = value(ramp.candidate(start_slot + u64::from(elapsed) * step)) {
            let (a, b) = (ramp.start.peak_amplification_nad, ramp.target.peak_amplification_nad);
            assert!(curve.peak_amplification_nad <= a.max(b));
            let widest = ramp.start.core_half_width_bps.max(ramp.target.core_half_width_bps);
            assert!(curve.core_half_width_bps <= widest.max(1));
            assert!(curve.fade_width_bps <= ramp.start.fade_width_bps.max(ramp.target.fade_width_bps));
        }
    }
}
