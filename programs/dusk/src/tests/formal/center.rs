use super::*;

/// `cargo test -p dusk --lib formal::history::center -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn center() {
    let mut v = Vectors::new("center");
    for _ in 0..1_000 * v.scale {
        if let Some(mut market) = pool(&mut v) {
            if v.pick(&[true, false, false, false]) {
                crowd(&mut market);
            }
            for _ in 0..8 {
                recenter(&mut v, market.clone());
            }
            guided_reshape(&mut v, market.clone());
            reshape(&mut v, market);
        }
    }
    for _ in 0..4_000 * v.scale {
        budget(&mut v);
    }
}

/// Deposits into both vaults in turn, until they own most of the pool. Such a
/// pool can hold a bucket that the split between its owners can't take.
fn crowd(market: &mut Market) {
    for _ in 0..8 {
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let mut after = market.clone();
            let reserve = after.ordinary_curve_point_nad().unwrap();
            let (point, decimals) = match asset {
                MarketAsset::Base => (reserve.base_reserve, after.base_side.asset_decimals),
                MarketAsset::Quote => (reserve.quote_reserve, after.quote_side.asset_decimals),
            };
            let amount = point / after.normalize_amount(1, decimals).unwrap();
            if after.deposit_single_sided(asset, amount as u64, 1).is_ok()
                && after.finalize_amm_transition_and_observe_risk(0).is_ok()
            {
                *market = after;
            }
        }
    }
}

fn retention(amm: &AmmState) -> Vec<u128> {
    vec![
        amm.retention_required_nad,
        amm.retention_stop_nad,
        amm.retention_hard_cap_nad,
        amm.retention_target_saturated.into(),
        amm.retention_target_stale.into(),
    ]
}

fn pending(target: &DeferredControllerTarget) -> Vec<u128> {
    vec![
        target.center_price_e18,
        target.created_slot.into(),
        target.required_nad,
        target.saturated.into(),
    ]
}

fn text(values: Vec<u128>) -> Vec<String> {
    values.iter().map(u128::to_string).collect()
}

/// A retention target as an earlier operation left it.
fn retain(v: &mut Vectors, amm: &mut AmmState) {
    let depth = amm.curve_depth_per_share_nad;
    let loss = v.pick(&[0, depth / 1_000_000, depth / 10_000, depth / 200, depth / 20]);
    amm.refresh_retention_target(depth, loss).unwrap();
    if v.rng.gen() {
        amm.mark_retention_target_stale();
    }
}

/// The fitted curve's depth behind a share at a point is the model's own; the
/// record has the points: the priced reserves, and those with the bucket paid
/// in, or zeros when there is no bucket or the vaults can't take it.
fn recenter(v: &mut Vectors, mut market: Market) {
    let spread = v.pick(&[0.000_1, 0.01, 0.1, 0.7]);
    market.amm.center_price_e18 = v.near(market.amm.center_price_e18, spread).max(1);
    if market.checkpoint_amm_neutral_inventory_raw(0, None).is_err() {
        return;
    }
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    let center = market.amm.center_price_e18;
    let layered = !market.config.amm.is_cpmm();
    if layered {
        market.config.amm.adjustment_step_nad =
            v.pick(&[0, NAD / 1_000_000, NAD / 10_000, NAD / 1_000, NAD / 100, NAD / 10]);
    }
    market.amm.price_ema_e18 = match v.pick(&[0, 1, 1, 2]) {
        0 => v.near(center, 0.001),
        1 => v.near(spot, 0.01),
        _ => v.near(spot, 0.7),
    }
    .max(1);
    let slot = v.rng.gen_range(5..1_000);
    market.amm.last_adjustment_slot = slot - 1 + v.pick(&[0, 0, 0, 0, 1, 2]) - v.pick(&[0, 0, 3]);
    for side in [&mut market.base_side, &mut market.quote_side] {
        let part = side.reserves.cash_reserve / v.pick(&[1, 10, 1_000, 100_000]);
        side.reserves.protected_recenter_reserve = v.pick(&[0, 0, 1]) * (v.near(part.into(), 2.0) as u64);
    }
    // A recorded depth that isn't the curve's, or a budget: neither can occur,
    // and both reach branches that nothing else does.
    let depth = market.amm.curve_depth_per_share_nad;
    if v.pick(&[true, false, false]) {
        let spread = v.pick(&[0.000_1, 0.01]);
        market.amm.curve_depth_per_share_nad = v.near(depth, spread);
    }
    let depth = market.amm.curve_depth_per_share_nad;
    market.amm.protected_floor_per_share_nad = match v.pick(&[0, 0, 0, 1, 2]) {
        0 => depth,
        1 => depth + v.small(20) as u128,
        _ => depth - depth / v.pick(&[10, 100, 10_000]),
    };
    let (depth, floor) = (depth, market.amm.protected_floor_per_share_nad);
    retain(v, &mut market.amm);
    if layered && v.rng.gen() {
        let toward = market.amm.price_ema_e18;
        market.amm.deferred_controller_target = DeferredControllerTarget {
            kind: DeferredControllerTarget::RECENTER,
            center_price_e18: match v.pick(&[0, 1, 1, 1]) {
                0 => v.near(center, 0.1),
                _ => (center * 4 + toward) / 5,
            }
            .max(1),
            required_nad: market.amm.retention_required_nad,
            created_slot: slot - v.pick(&[0, 1, 1, 2, 3]),
            saturated: v.rng.gen(),
            ..DeferredControllerTarget::default()
        };
    }
    let start = market.ordinary_curve_point_nad().unwrap();
    let buckets = [
        market.base_side.reserves.protected_recenter_reserve,
        market.quote_side.reserves.protected_recenter_reserve,
    ];
    let filled = buckets != [0, 0];
    let rich = || -> Result<ConcentratedCurvePoint> {
        let mut paid = market.clone();
        for (side, bucket) in [(&mut paid.base_side, buckets[0]), (&mut paid.quote_side, buckets[1])] {
            side.reserves.protected_recenter_reserve = 0;
            side.credit_reserve(bucket, true)?;
        }
        paid.ordinary_curve_point_nad()
    };
    let rich = if filled {
        rich().unwrap_or_default()
    } else {
        ConcentratedCurvePoint::default()
    };
    let supply = market
        .normalize_amount(
            market.base_side.shares.srlp_supply.into(),
            market.base_side.asset_decimals,
        )
        .unwrap();
    let parameters = market.config.amm.concentrated_curve_parameters().unwrap();
    let mut input: Vec<u128> = vec![
        parameters.peak_amplification_nad.into(),
        parameters.core_half_width_bps.into(),
        parameters.fade_width_bps.into(),
        market.config.amm.adjustment_step_nad.into(),
        slot.into(),
        market.amm.price_ema_e18,
        spot,
        center,
        market.amm.last_adjustment_slot.into(),
        depth,
        floor,
    ];
    input.extend(retention(&market.amm));
    input.extend(pending(&market.amm.deferred_controller_target));
    input.extend([
        start.base_reserve,
        start.quote_reserve,
        rich.base_reserve,
        rich.quote_reserve,
    ]);
    input.extend([filled.into(), supply]);
    let kept = market.amm.concentrated_curve_cache;
    v.line("recenter", &input, || {
        market.advance_one_amm_controller_target(slot)?;
        let amm = &market.amm;
        let mut output = vec![
            amm.center_price_e18,
            amm.last_adjustment_slot.into(),
            amm.curve_depth_per_share_nad,
            amm.protected_floor_per_share_nad,
        ];
        output.extend(retention(amm));
        output.extend(pending(&amm.deferred_controller_target));
        let filled = [&market.base_side, &market.quote_side]
            .iter()
            .any(|side| side.reserves.protected_recenter_reserve > 0);
        output.push(filled.into());
        // The curve is the one at the pool's own point: as before, or fitted
        // around the new center to the reserves it now has.
        let fits = amm.concentrated_curve_cache == kept && amm.center_price_e18 == center
            || fitted(&market, market.ordinary_curve_point_nad()?)? == amm.concentrated_curve_cache;
        output.push((fits || floor < depth).into());
        output.push(amm.retain_dynamic_surcharge.into());
        Ok(text(output))
    });
}

/// A new shape keeps the budget's part of the depth.
fn reshape(v: &mut Vectors, mut market: Market) {
    let supply = market
        .normalize_amount(
            market.base_side.shares.srlp_supply.into(),
            market.base_side.asset_decimals,
        )
        .unwrap();
    let (amplification, core, fade) = v.pick(&[(1, 0, 0), (4, 100, 0), (4, 100, 400), (50, 50, 50), (200, 20, 30)]);
    market.config.amm.peak_amplification_nad = amplification * NAD;
    market.config.amm.core_half_width_bps = core;
    market.config.amm.fade_width_bps = fade;
    let depth = market.amm.curve_depth_per_share_nad;
    let floor = v.pick(&[depth, depth, depth - depth / 100, depth / 2, depth + 5]);
    market.amm.protected_floor_per_share_nad = floor;
    let start = market.ordinary_curve_point_nad().unwrap();
    let input: [u128; 9] = [
        u128::from(amplification * NAD),
        core.into(),
        fade.into(),
        market.amm.center_price_e18,
        start.base_reserve,
        start.quote_reserve,
        supply,
        depth,
        floor,
    ];
    v.line("reshape", &input, || {
        market.apply_concentrated_curve_parameter_update(1)?;
        let amm = &market.amm;
        Ok(text(vec![
            amm.curve_depth_per_share_nad,
            amm.protected_floor_per_share_nad,
        ]))
    });
}

/// On a guided curve a new shape also moves the recognized tail and the depths that admit debt.
fn guided_reshape(v: &mut Vectors, mut market: Market) {
    let start = market.ordinary_curve_point_nad().unwrap();
    let center = market.amm.center_price_e18;
    let reference = v.near(center, 0.7).max(1);
    let lambda = v.pick(&[1, 3_000, 9_999]);
    bind_test_oracle(&mut market, lambda, reference);
    let cache = market.amm.concentrated_curve_cache;
    let shares = [market.base_hlp_vault.srlp_shares, market.quote_hlp_vault.srlp_shares];
    let whole = market.base_side.shares.srlp_supply;
    let ordinary = whole - shares[0] - shares[1];
    let (near, some) = (v.near(cache.tail_liquidity, 1.0), v.near(ordinary.into(), 0.3) as u64);
    market.oracle.recognized_tail_liquidity = v.pick(&[cache.tail_liquidity, near, near]);
    market.oracle.recognized_ordinary_supply = v.pick(&[ordinary, ordinary, some, 0]);
    let depth = cache.tail_liquidity + cache.concentrated_liquidity;
    for recorded in [
        &mut market.risk.observed_curve_depth_nad,
        &mut market.risk.curve_depth_ema_nad,
        &mut market.risk.admission_curve_depth_nad,
    ] {
        let near = v.near(depth, 1.0);
        *recorded = v.pick(&[0, depth, near, near, near]);
    }
    market.config.curve_depth_ema_half_life_ms = v.pick(&[60_000, 600_000, 86_400_000]);
    let slot = market.last_update_slot + v.pick(&[0, 1, 1_000, 1_000_000]);
    let (amplification, core, fade) = v.pick(&[(1, 0, 0), (4, 100, 0), (4, 100, 400), (50, 50, 50), (200, 20, 30)]);
    market.config.amm.peak_amplification_nad = amplification * NAD;
    market.config.amm.core_half_width_bps = core;
    market.config.amm.fade_width_bps = fade;
    let input: [u128; 21] = [
        u128::from(amplification * NAD),
        core.into(),
        fade.into(),
        center,
        start.base_reserve,
        start.quote_reserve,
        whole.into(),
        ordinary.into(),
        cache.tail_liquidity,
        cache.concentrated_liquidity,
        market.oracle.recognized_tail_liquidity,
        market.oracle.recognized_ordinary_supply.into(),
        market.risk.observed_curve_depth_nad,
        market.risk.curve_depth_ema_nad,
        market.risk.admission_curve_depth_nad,
        market.last_update_slot.into(),
        slot.into(),
        market.config.curve_depth_ema_half_life_ms.into(),
        reference,
        lambda.into(),
        market.oracle.policy.adjustment_cap_nad.into(),
    ];
    v.line("guided_reshape", &input, || {
        market.apply_concentrated_curve_parameter_update(slot)?;
        let risk = &market.risk;
        Ok(text(vec![
            market.oracle.recognized_tail_liquidity,
            market.oracle.recognized_ordinary_supply.into(),
            risk.observed_curve_depth_nad,
            risk.curve_depth_ema_nad,
            risk.admission_curve_depth_nad,
        ]))
    });
}

/// The budget and the retention target on their own, at any magnitude.
fn budget(v: &mut Vectors) {
    let (depth, loss) = (v.int(128), v.int(128));
    v.line("retention_target", &[depth, loss], || {
        let t = retention_target(depth, loss)?;
        Ok(text(vec![
            t.required_nad,
            t.stop_nad,
            t.hard_cap_nad,
            t.saturated.into(),
        ]))
    });
    let depth = v.int(110);
    let (floor, near, far) = (v.near(depth, 0.1), v.near(depth, 0.1), v.int(128));
    let mut amm = AmmState {
        curve_depth_per_share_nad: depth,
        protected_floor_per_share_nad: v.pick(&[depth, floor]),
        ..AmmState::default()
    };
    retain(v, &mut amm);
    let next = v.pick(&[0, near, far]);
    let kind = v.pick(&[0_u128, 1, 2]);
    let mut input = vec![
        kind,
        amm.curve_depth_per_share_nad,
        amm.protected_floor_per_share_nad,
        next,
    ];
    input.extend(retention(&amm));
    v.line("depth_budget", &input, || {
        match kind {
            0 => amm.checkpoint_neutral_liquidity(next),
            1 => amm.checkpoint_recenter_or_loss(next),
            _ => amm.mark_retention_target_stale(),
        }
        let mut output = vec![amm.curve_depth_per_share_nad, amm.protected_floor_per_share_nad];
        output.extend(retention(&amm));
        output.push(amm.retain_dynamic_surcharge.into());
        Ok(text(output))
    });
}
