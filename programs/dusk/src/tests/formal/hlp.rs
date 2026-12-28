use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::hlp -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn hlp() {
    let mut v = Vectors::new("hlp");
    let one = NAD as u128;
    for _ in 0..2_000 * v.scale {
        // Indexes from the initial one to a debt step of thousands of atoms.
        let (usual, coarse, free) = (one + v.int(30), one + v.int(44), v.int(70));
        let index = v.pick(&[usual, coarse, free]);
        // No longer recorded: `debt_step` (`hlp_debt_step_atoms`) and `hlp_debt`
        // (`canonical_debt_for_proportional_claim_with_carry`). Both were removed
        // when trades began to rebuild a vault from its equity and debt together
        // and to pay its settlement rounding (`hlp_rounding_atoms` rounds the
        // index up and adds a share of the curve).
        #[cfg(any())]
        {
            vector!(v, "debt_step", [index], hlp_debt_step_atoms(index) => out => [out]);

            let (reserve, vault) = (v.int(66), v.small(62));
            let (small, close) = (v.small(63), v.near(vault.into(), 3.0) as u64);
            let supply = vault.saturating_add(v.pick(&[small, close, 1_000]));
            let carried = v.pick(&[0, 0, 1, u64::from(u32::MAX)]).min(v.small(63));
            let claim = reserve * u128::from(vault) / u128::from(supply - vault).max(1);
            let quoted = v.near(claim, 1e-3).saturating_add(v.int(3)).min(u64::MAX.into()) as u64;
            for quoted in [None, Some(quoted)] {
                let input = [
                    reserve,
                    vault.into(),
                    supply.into(),
                    index,
                    carried.into(),
                    quoted.is_some().into(),
                    quoted.unwrap_or(0).into(),
                ];
                vector!(v, "hlp_debt", [input[0], input[1], input[2], input[3], input[4], input[5], input[6]],
                    canonical_debt_for_proportional_claim_with_carry(reserve, vault, supply, index, carried, quoted)?
                        => (shares, debt) => [shares, debt]);
            }
        }

        let (shares, supply) = (v.int(80), v.small(64));
        let amount = v.pick(&[1, supply / 2, supply, supply.saturating_sub(1)]);
        let some = v.small(64).min(supply);
        for amount in [amount, some] {
            vector!(v, "hlp_exit", [shares, u128::from(amount), u128::from(supply), index],
                hlp_exit_debt_shares(shares, amount, supply, index)? => out => [out]);
        }
        let burned = v.near(shares / 3, 2.0);
        vector!(v, "hlp_exit_repaid", [shares, burned, index],
            hlp_exit_debt_repaid(shares, burned, index)? => out => [out]);

        let mut market = crate::state::Market::default();
        let cash = v.small(64);
        let held = u128::from(cash) * one / index.max(1);
        let (free, near) = (v.int(70), v.near(held, 0.7));
        market.base_side.reserves.cash_reserve = cash;
        market.debt.base_borrow_index_nad = index;
        market.quote_hlp_vault.debt_shares = v.pick(&[0, free, near, near, held]);
        let shares = market.quote_hlp_vault.debt_shares;
        vector!(v, "headroom", [u128::from(cash), shares, index],
            market.hlp_funding_headroom(crate::state::MarketAsset::Base)? => out => [out]);
        kept_point(&mut v);
        remainder(&mut v);
        hedge(&mut v);
    }
    for _ in 0..500 * v.scale {
        settlements(&mut v, false);
        settlements(&mut v, true);
    }
}

const ASSETS: [MarketAsset; 2] = [MarketAsset::Base, MarketAsset::Quote];

/// The public debt shares of an asset and their principal, of borrowers or of leveraged positions.
fn public_debt(debt: &mut Debt, asset: MarketAsset, isolated: bool) -> (&mut u128, &mut u64) {
    match (asset, isolated) {
        (MarketAsset::Base, false) => (&mut debt.fixed_base_shares, &mut debt.fixed_base_principal),
        (MarketAsset::Quote, false) => (&mut debt.fixed_quote_shares, &mut debt.fixed_quote_principal),
        (MarketAsset::Base, true) => (&mut debt.isolated_base_shares, &mut debt.isolated_base_principal),
        (MarketAsset::Quote, true) => (&mut debt.isolated_quote_shares, &mut debt.isolated_quote_principal),
    }
}

/// The collateral of the side's leveraged positions.
fn exposure(market: &mut Market, asset: MarketAsset) -> &mut u64 {
    match asset {
        MarketAsset::Base => &mut market.debt.leverage_base_collateral,
        MarketAsset::Quote => &mut market.debt.leverage_quote_collateral,
    }
}

/// Lends to the public as `borrow` does: the debt shares, rounded up, and the principal that leaves as cash. What
/// the shares owe above it is interest at once.
fn lend(market: &mut Market, asset: MarketAsset, amount: u64, isolated: bool) -> Option<(u128, u64)> {
    let index = market.debt.borrow_index(asset);
    let shares = Debt::debt_to_shares(amount, index).ok()?;
    let (total, principal) = public_debt(&mut market.debt, asset, isolated);
    let before = Debt::shares_to_debt(*total, index).ok()?;
    *total += shares;
    *principal = principal.checked_add(amount)?;
    let grown = Debt::shares_to_debt(*total, index).ok()? - before;
    let reserves = &mut market.side_mut(asset).reserves;
    reserves.cash_reserve = reserves.cash_reserve.checked_sub(amount)?;
    reserves.live_reserve += grown - u128::from(amount);
    market.recognize_interest(asset).ok()?;
    (amount > 0).then_some((shares, amount))
}

/// The priced point a loss keeps, and what the inventory holds beyond it.
fn kept_point(v: &mut Vectors) {
    use crate::transitions::amm::{pricing_offsets_within, ConcentratedCurvePoint};
    let point = |base_reserve, quote_reserve| ConcentratedCurvePoint {
        base_reserve,
        quote_reserve,
    };
    let (x, y) = (v.int(90), v.int(90));
    let mut left = |reserve: u128| {
        let (free, near, close) = (v.int(90), v.near(reserve, 2.0), v.near(reserve, 1e-9));
        v.pick(&[free, near, near, close, reserve, 0])
    };
    let (base, quote) = (left(x), left(y));
    vector!(v, "kept_point", [x, y, base, quote],
        {
            let kept = point(x, y).within_inventory(point(base, quote))?;
            let rest = pricing_offsets_within(kept, point(base, quote))?;
            (kept, rest)
        } => (kept, rest) =>
            [kept.base_reserve, kept.quote_reserve, rest.0.unsigned_abs(), rest.1.unsigned_abs()]);
    vector!(v, "rests", [x, y, base, quote],
        pricing_offsets_within(point(x, y), point(base, quote))?
            => rest => [rest.0.unsigned_abs(), rest.1.unsigned_abs()]);
}

/// How the unpriced remainder is bounded, follows the supply, and returns to
/// the curve.
fn remainder(v: &mut Vectors) {
    let mut market = crate::state::Market {
        version: crate::constants::MARKET_LAYOUT_VERSION,
        ..crate::state::Market::default()
    };
    let decimals = [v.pick(&[0_u8, 6, 6, 9, 18]), v.pick(&[0_u8, 6, 6, 9, 18])];
    let unit = decimals.map(|d| 10_u128.pow(u32::from(decimals[0].max(decimals[1]).max(12) - d)));
    (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
    let atoms = [v.small(50) + 1_000, v.small(50) + 1_000];
    for (side, atoms) in [(&mut market.base_side, atoms[0]), (&mut market.quote_side, atoms[1])] {
        side.reserves.cash_reserve = atoms;
        side.reserves.live_reserve = atoms.into();
    }
    let supply = crate::constants::MIN_LIQUIDITY + v.small(50) + 1;
    market.base_side.shares.srlp_supply = supply;
    market.quote_side.shares.srlp_supply = supply;
    if v.rng.gen_ratio(1, 2) {
        market.config.amm.peak_amplification_nad = 4 * NAD;
        market.config.amm.core_half_width_bps = 100;
        market.config.amm.fade_width_bps = v.pick(&[0, 400]);
    }
    // Fee compounding is gone; the program always runs compounding 0.
    // Some pools start outside the price range the program supports.
    if market.prepare_amm_for_swap(0).is_err() {
        return;
    }

    let inventory = [u128::from(atoms[0]) * unit[0], u128::from(atoms[1]) * unit[1]];
    let mut rest = |inventory: u128| {
        let (half, over, dust) = (v.near(inventory / 2, 0.6), v.near(inventory, 1.0), v.int(20));
        v.pick(&[0, half, half, over, inventory - 1, dust.min(inventory)])
    };
    let rest = [rest(inventory[0]), rest(inventory[1])];
    let set = |market: &mut crate::state::Market, rest: [u128; 2]| {
        market.amm.hlp_funding_base_pricing_offset_nad = -(rest[0] as i128);
        market.amm.hlp_funding_quote_pricing_offset_nad = -(rest[1] as i128);
    };
    let get = |market: &crate::state::Market| {
        [
            market.amm.hlp_funding_base_pricing_offset_nad,
            market.amm.hlp_funding_quote_pricing_offset_nad,
        ]
        .map(|offset| {
            assert!(offset <= 0);
            offset.unsigned_abs()
        })
    };

    set(&mut market, rest);
    vector!(v, "bound_rest", [inventory[0], inventory[1], rest[0], rest[1]],
        {
            let mut market = market.clone();
            market.bound_unpriced_funding_inventory()?;
            get(&market)
        } => rest => [rest[0], rest[1]]);

    // No longer recorded: `scale_rest` (`Market::scale_hlp_pricing_offsets`).
    // An LP deposit or exit now scales the priced point with the shares that
    // own it (`scale_hlp_pricing_point`) and the remainder is what is left.
    #[cfg(any())]
    {
        let shares = [v.small(40).min(supply / 3), v.small(40).min(supply / 3)].map(|s| s * v.pick(&[0, 1]));
        let close = supply.saturating_sub(v.small(20));
        let before = v.pick(&[supply, supply + 1, supply * 2, supply / 2, close]);
        let scaled = [
            before.into(),
            supply.into(),
            u128::from(shares[0] + shares[1]),
            rest[0],
            rest[1],
        ];
        vector!(v, "scale_rest", [scaled[0], scaled[1], scaled[2], scaled[3], scaled[4]],
            {
                let mut market = market.clone();
                (market.base_hlp_vault.srlp_shares, market.quote_hlp_vault.srlp_shares) = (shares[0], shares[1]);
                market.scale_hlp_pricing_offsets(before)?;
                get(&market)
            } => rest => [rest[0], rest[1]]);
    }

    // Only a remainder the inventory covers can return to the curve.
    let rest = [0, 1].map(|side| rest[side].min(inventory[side] - inventory[side] / 1_000));
    // Far outside the launch prices no curve may fit, and the program then
    // skips the step.
    let priced = [inventory[0] - rest[0], inventory[1] - rest[1]];
    let (low, high) = (priced[0].min(priced[1]), priced[0].max(priced[1]));
    if low < 1_000_000 || high / low > 1_000_000_000 {
        return;
    }
    set(&mut market, rest);
    let side = v.pick(&[0, 1]);
    let (small, near) = (
        v.small(24),
        v.near(rest[side] / unit[side], 3.0).min(u64::MAX.into()) as u64,
    );
    let fee = v.pick(&[0, 1, 2, 3, small, near, near]);
    let protocol = v.pick(&[0, 1_000, 4_999, 10_000]);
    // The compounding rate, which the program now always has at zero.
    let compounding = 0_u16;
    let input = [
        unit[side],
        fee.into(),
        u128::from(protocol),
        u128::from(compounding),
        rest[side],
        rest[1 - side],
    ];
    vector!(v, "refill", [input[0], input[1], input[2], input[3], input[4], input[5]],
        {
            let asset = [crate::state::MarketAsset::Base, crate::state::MarketAsset::Quote][side];
            let stepped = market.refill_depth_from_fee(asset, fee, protocol)?.is_some();
            let rest = get(&market);
            (rest, u128::from(stepped))
        } => (after, stepped) => [after[side], after[1 - side], stepped]);
}

/// The hedge rebuilt around ordinary reserves, and the point it is priced at.
fn hedge(v: &mut Vectors) {
    use crate::transitions::liquidity::hlp::integrated::{reconstruct_hlp_endpoint, IntegratedCurveState};
    let bits = v.pick(&[20, 60, 85]);
    let (base, quote) = (v.int(bits) + 1, v.int(bits) + 1);
    let mut near = |value: u128| {
        let (near, free) = (v.near(value, 3.0), v.int(bits));
        v.pick(&[0, near, near, free])
    };
    let equity = [near(base), near(quote)];
    // No longer recorded: `ownership` (`reconstruct_hlp_ownership`), removed
    // when trades began to settle each vault from its equity and debt at the
    // trade's end price.
    #[cfg(any())]
    {
        let ordinary = v.small(50) + 1;
        let input = [base, quote, equity[0], equity[1], ordinary.into()];
        vector!(v, "ownership", [input[0], input[1], input[2], input[3], input[4]],
            reconstruct_hlp_ownership(ordinary, base, quote, equity[0], equity[1])?
                => out => [out.base_hlp_srlp_shares, out.quote_hlp_srlp_shares, out.total_srlp_supply]);
    }

    let atoms = [v.pick(&[1, 1_000, 1_000_000]), v.pick(&[1, 1_000_000, 10_u128.pow(12)])];
    let mut offset = |value: u128, sign: &[i128]| v.pick(sign) * v.near(value / 20, 2.0) as i128;
    let mut state = IntegratedCurveState {
        ordinary_base: base,
        ordinary_quote: quote,
        ordinary_base_book_offset: offset(base, &[0, 0, 1, -1]),
        ordinary_quote_book_offset: offset(quote, &[0, 0, 1, -1]),
        base_hlp_equity: equity[0],
        quote_hlp_equity: equity[1],
        base_atom_nad: atoms[0],
        quote_atom_nad: atoms[1],
        frozen_base_curve_offset_nad: offset(base, &[0, 0, -1]),
        frozen_quote_curve_offset_nad: offset(quote, &[0, 0, -1]),
        base_pricing_offset_nad: offset(base, &[0, 0, -1]),
        quote_pricing_offset_nad: offset(quote, &[0, 0, -1]),
        frozen_hlp_mask: v.pick(&[0, 0, 0, 0, 1, 2, 3]),
        ..IntegratedCurveState::default()
    };
    // Funding carry is gone: no vault carries interest in its debt, so both
    // carries are recorded as zero and their covers, which the price only
    // valued, are zero.
    let (base_carry, quote_carry) = (0_u64, 0_u64);
    // A frozen vault has no equity and keeps a leg.
    if state.frozen_hlp_mask & 1 != 0 {
        state.base_hlp_equity = 0;
        state.base_hlp_quote_debt = v.near(quote / 5, 2.0);
    }
    if state.frozen_hlp_mask & 2 != 0 {
        state.quote_hlp_equity = 0;
        state.quote_hlp_base_debt = v.near(base / 5, 2.0);
    }
    let spot = mul_div_u128(quote, 1_000_000_000_000_000_000, base).unwrap_or(1);
    let price = v.near(spot, 0.5).clamp(1, i128::MAX as u128);
    let signed = |value: u128| i128::try_from(value).unwrap();
    let input = [
        signed(base),
        signed(quote),
        state.ordinary_base_book_offset,
        state.ordinary_quote_book_offset,
        signed(state.base_hlp_equity),
        signed(state.quote_hlp_equity),
        signed(atoms[0]),
        signed(atoms[1]),
        base_carry.into(),
        quote_carry.into(),
        state.frozen_hlp_mask.into(),
        signed(state.quote_hlp_base_debt),
        signed(state.base_hlp_quote_debt),
        state.frozen_base_curve_offset_nad,
        state.frozen_quote_curve_offset_nad,
        state.base_pricing_offset_nad,
        state.quote_pricing_offset_nad,
        signed(price),
    ];
    v.line("hedge", &input, || {
        let mut state = state;
        let out = reconstruct_hlp_endpoint(state)?;
        let point = state.reconstructed_curve_point()?;
        let mut parts = vec![
            out.total_base,
            out.total_quote,
            out.quote_hlp_base_debt,
            out.base_hlp_quote_debt,
        ];
        // The carry covers, which no longer exist.
        parts.extend([0, 0]);
        // `none` is a point outside the positive quadrant.
        parts.extend(point.map_or([0, 0], |point| [point.base_reserve, point.quote_reserve]));
        // Anchoring puts the point on the traded reserves, where it stays.
        state.anchor_pricing_point()?;
        state.ordinary_base += base / 3;
        state.ordinary_quote -= quote / 4;
        let point = state.reconstructed_curve_point()?.unwrap();
        parts.extend([point.base_reserve, point.quote_reserve]);
        Ok(parts.iter().map(|part| part.to_string()).collect())
    });
}

/// A pool with random tokens, reserves, curve and vaults: the market, its decimals and the atoms it started with.
fn pool(v: &mut Vectors) -> Option<(Market, [u8; 2], [u64; 2])> {
    use crate::{
        constants::{MARKET_LAYOUT_VERSION, MIN_HALF_LIFE_MS},
        state::AmmConfig,
    };
    let one = NAD as u128;
    let decimals = [0, 1].map(|_| v.pick(&[0_u8, 2, 6, 6, 9]));
    let atoms = [0, 1].map(|_| 10_000 + v.small(46));
    let index = [0, 1].map(|_| {
        let coarse = one + v.int(34);
        v.pick(&[one, one + one / 3, coarse])
    });
    let mut market = Market {
        version: MARKET_LAYOUT_VERSION,
        ..Market::default()
    };
    (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
    let supply = (atoms[0] as f64 * atoms[1] as f64).sqrt() as u64 / v.pick(&[1, 1, 100]) + 2_000;
    for (side, atoms) in [(&mut market.base_side, atoms[0]), (&mut market.quote_side, atoms[1])] {
        side.reserves.cash_reserve = atoms;
        side.reserves.live_reserve = atoms.into();
        side.shares.srlp_supply = supply;
    }
    (market.debt.base_borrow_index_nad, market.debt.quote_borrow_index_nad) = (index[0], index[1]);
    market.config.swap_fee_bps = v.pick(&[1, 30, 300]);
    market.config.settlement_divergence_bps = 10_000;
    market.config.target_hlp_leverage_bps = 20_000;
    let (amplification, core, fade) = v.pick(&[(1, 0, 0), (4, 100, 0), (4, 100, 400), (200, 20, 30)]);
    market.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: core,
        fade_width_bps: fade,
        // Fee compounding is gone; the program always runs compounding 0.
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        ..AmmConfig::default()
    };
    if market.prepare_amm_for_swap(0).is_err() || market.refresh_risk().is_err() {
        return None;
    }
    market.synchronize_tranche_income();
    let assets = [MarketAsset::Base, MarketAsset::Quote];
    for (side, asset) in assets.into_iter().enumerate() {
        let amount = atoms[side] / v.pick(&[1, 3, 10, 100, 1_000]);
        let mut after = market.clone();
        if v.rng.gen_ratio(2, 3)
            && after.deposit_single_sided(asset, amount, 1).is_ok()
            && after.finalize_amm_transition_and_observe_risk(0).is_ok()
        {
            market = after;
        }
    }
    Some((market, decimals, atoms))
}

/// Interest on every debt, sometimes more than a vault is worth.
fn grow(v: &mut Vectors, market: &mut Market) -> Option<()> {
    for asset in ASSETS {
        let growth = v.pick(&[0, 0, 1, 30, 1_000, 20_000]);
        let growth = v.near(growth, 1.0);
        accrue(market, asset, growth)?;
    }
    market.assert_market_invariants().ok()
}

/// Raises a borrow index by some basis points. The public's interest is a receivable of the pool.
fn accrue(market: &mut Market, asset: MarketAsset, growth: u128) -> Option<()> {
    let owed = |market: &Market| {
        let fixed = match asset {
            MarketAsset::Base => market.debt.fixed_base_debt(),
            MarketAsset::Quote => market.debt.fixed_quote_debt(),
        };
        Some(fixed.ok()? + market.debt.isolated_debt(asset).ok()?)
    };
    let before = owed(market)?;
    let index = match asset {
        MarketAsset::Base => &mut market.debt.base_borrow_index_nad,
        MarketAsset::Quote => &mut market.debt.quote_borrow_index_nad,
    };
    *index += *index * growth / 10_000;
    let interest = owed(market)? - before;
    market.side_mut(asset).reserves.live_reserve += interest;
    market.recognize_accrued_interest(asset).ok()?;
    Some(())
}

/// Lends out so much cash that the vaults' interest can hardly be paid, or not at all.
fn strain(v: &mut Vectors, market: &mut Market, request: crate::transitions::amm::SwapRequest) -> Option<()> {
    let mut trial = market.clone();
    let prepared = request.prepare(&mut trial).ok()?;
    let plan = prepared.concentrated_transition.as_ref()?;
    let out = prepared.quote.gross_amount_out;
    let floors = plan.interest_cash_floors(&trial, request.asset_in, out, None).ok()?;
    let asset = v.pick(&ASSETS);
    let floor = match asset {
        MarketAsset::Base => floors.base,
        MarketAsset::Quote => floors.quote,
    };
    let out = if asset == request.asset_in { 0 } else { out };
    let left = out + v.near(u128::from(floor - out), 1.0) as u64 + v.pick(&[0, 1, 2]);
    let cash = market.side(asset).reserves.cash_reserve;
    if left < cash {
        lend(market, asset, cash - left, false)?;
    }
    Some(())
}

/// How a trade finds the pool. A trade no longer leaves the vaults' interest in their debts (funding carry is
/// gone), so the carry flag is always zero and the covers are zero.
fn start_state(v: &mut Vectors, market: &Market) {
    let parameters = market.config.amm.concentrated_curve_parameters().unwrap();
    let curve = market.amm.concentrated_curve_cache;
    let reserves = market.curve_reserves_nad().unwrap();
    let vaults = [market.base_hlp_vault, market.quote_hlp_vault];
    let owed =
        |vault: &HlpVault, asset| Debt::shares_to_debt(vault.debt_shares, market.debt.borrow_index(asset)).unwrap();
    let frozen = market.frozen_curve_offsets().unwrap();
    let signed = |value: u128| i128::try_from(value).unwrap();
    let anchored = market.amm.bucket_price_anchor || vaults.iter().any(|vault| vault.write_off_recovery_exempt > 0);
    let input = [
        signed(reserves.base),
        signed(reserves.quote),
        market.base_side.shares.srlp_supply.into(),
        vaults[0].srlp_shares.into(),
        vaults[1].srlp_shares.into(),
        signed(market.normalize_amount(1, market.base_side.asset_decimals).unwrap()),
        signed(market.normalize_amount(1, market.quote_side.asset_decimals).unwrap()),
        vaults[1].hlp_live_reserve(MarketAsset::Base).into(),
        vaults[0].hlp_live_reserve(MarketAsset::Quote).into(),
        signed(owed(&vaults[1], MarketAsset::Base)),
        signed(owed(&vaults[0], MarketAsset::Quote)),
        vaults[1].debt_principal.into(),
        vaults[0].debt_principal.into(),
        market.amm.frozen_hlp_mask.into(),
        frozen.0,
        frozen.1,
        market.amm.hlp_funding_base_pricing_offset_nad,
        market.amm.hlp_funding_quote_pricing_offset_nad,
        anchored.into(),
        0,
        parameters.peak_amplification_nad.into(),
        parameters.core_half_width_bps.into(),
        parameters.fade_width_bps.into(),
        signed(market.current_curve_center_price_e18().unwrap()),
        signed(curve.tail_liquidity),
        signed(curve.concentrated_liquidity),
    ];
    v.line("start_state", &input, || {
        let state = market.integrated_curve_state_nad()?;
        let amounts = [
            state.ordinary_base,
            state.ordinary_quote,
            state.base_hlp_equity,
            state.quote_hlp_equity,
            state.quote_hlp_base_debt,
            state.base_hlp_quote_debt,
            // The carry covers, which no longer exist.
            0,
            0,
        ];
        let offsets = [
            state.ordinary_base_book_offset,
            state.ordinary_quote_book_offset,
            state.base_pricing_offset_nad,
            state.quote_pricing_offset_nad,
        ];
        Ok(amounts
            .iter()
            .map(u128::to_string)
            .chain(offsets.iter().map(i128::to_string))
            .collect())
    });
}

/// What every rebuild line records before its own inputs (`formal/lean` `Settlement.lean`): the srLP claims
/// of the shares outside active vaults and the vaults' equities at the endpoint, those shares, the units of an
/// atom, the borrow indexes, the price the vaults are marked at, each vault's receipts and principal receipts,
/// the frozen mask, and each vault as it is: srLP shares, debt shares, debt principal and the reserve its debt
/// funds.
pub(super) fn rebuild_inputs(market: &Market, end: &IntegratedCurveState, price_e18: u128) -> Option<Vec<u128>> {
    let own = end.ownership_basis().ok()?;
    let vaults = [market.base_hlp_vault, market.quote_hlp_vault];
    let frozen = ASSETS.map(|asset| market.hlp_frozen(asset));
    let active = [0, 1].map(|side| if frozen[side] { 0 } else { vaults[side].srlp_shares });
    let supply = market.base_side.shares.srlp_supply - active[0] - active[1];
    let unit = ASSETS.map(|asset| market.normalize_amount(1, market.side(asset).asset_decimals).unwrap());
    let mut input = vec![
        own.0,
        own.1,
        end.base_hlp_equity,
        end.quote_hlp_equity,
        supply.into(),
        unit[0],
        unit[1],
        market.debt.base_borrow_index_nad,
        market.debt.quote_borrow_index_nad,
        price_e18,
    ];
    for vault in vaults {
        input.extend([u128::from(vault.hlp_supply), vault.principal_supply().ok()?.into()]);
    }
    input.push(market.amm.frozen_hlp_mask.into());
    for (vault, borrowed) in vaults.iter().zip([MarketAsset::Quote, MarketAsset::Base]) {
        input.extend([
            vault.srlp_shares.into(),
            vault.debt_shares,
            vault.debt_principal.into(),
            vault.hlp_live_reserve(borrowed).into(),
        ]);
    }
    Some(input)
}

/// What a rebuild installs (`ConcentratedHlpTransition`): each vault's srLP shares, debt shares and debt in atoms,
/// the leftovers its holders are owed in target atoms, and both curve reserves in atoms.
pub(super) fn rebuild_outputs(plan: &ConcentratedHlpTransition) -> Vec<String> {
    [
        u128::from(plan.final_base_srlp_shares),
        plan.final_quote_srlp_shares.into(),
        plan.final_base_debt_shares,
        plan.final_base_debt.into(),
        plan.final_quote_debt_shares,
        plan.final_quote_debt.into(),
        plan.base_leftover.into(),
        plan.quote_leftover.into(),
        plan.final_base_curve_reserve.into(),
        plan.final_quote_curve_reserve.into(),
    ]
    .map(|value| value.to_string())
    .to_vec()
}

/// The hedges rebuilt around the reserves the pool holds, as after a write-off
/// (`prepare_concentrated_hlp_transition_at_current_state`): the rebuild inputs, then both curve reserves and
/// the reserves the vaults' debts fund now, in atoms.
fn rebuilt(v: &mut Vectors, market: &Market) {
    let (Ok(state), Ok(prices)) = (market.integrated_curve_state_nad(), current_hlp_curve_prices(market)) else {
        return;
    };
    let Some(mut input) = rebuild_inputs(market, &state, prices.base_in_quote_e18()) else {
        return;
    };
    for asset in ASSETS {
        input.push(market.curve_reserve(asset).unwrap().into());
    }
    for asset in ASSETS {
        input.push(market.hlp_live_reserve(asset).unwrap());
    }
    if v.line("rebuilt", &input, || {
        let plan = prepare_concentrated_hlp_transition_at_current_state(market)?;
        Ok(rebuild_outputs(&plan))
    }) {
        let mut installed = market.clone();
        let refusal = installed.rebuild_hlp_vaults().err().map(|e| format!("{e:?}"));
        v.installed(&installed, refusal);
    }
}

/// Swaps in hedged pools: how each trade ends, what its settlement installs,
/// and the ordinary reserves the next trade reads back. With `owed` the vaults
/// owe interest, which a trade pays or carries, and one that owes more than it
/// is worth is frozen.
fn settlements(v: &mut Vectors, owed: bool) {
    use crate::{state::ProtocolAuctionSplit, transitions::amm::SwapRequest};
    let Some((mut market, decimals, atoms)) = pool(v) else {
        return;
    };
    let unit = decimals.map(|d| 10_u128.pow(u32::from(12 - d)));
    let assets = [MarketAsset::Base, MarketAsset::Quote];
    if owed {
        market.protocol_interest_markup_bps = v.pick(&[0, 1_000, 10_000]);
    }
    for _ in 0..8 {
        let side = v.pick(&[0, 1]);
        let share = atoms[side] / v.pick(&[10, 100, 1_000]);
        let amount = v.pick(&[1, share, share, share]);
        // Around the price of one atom of the other token.
        let atom = v.near(u128::from(atoms[side] / atoms[1 - side]) + 1, 1.0) as u64;
        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in: assets[side],
            reserve_credit: v.pick(&[amount, atom, atom]).max(1),
            protocol_fee_bps: 0,
        };
        if owed {
            let mut next = market.clone();
            if grow(v, &mut next).is_none() || (v.rng.gen() && strain(v, &mut next, request).is_none()) {
                continue;
            }
            market = next;
            start_state(v, &market);
        }
        let mut after = market.clone();
        let Ok(mut prepared) = request.prepare(&mut after) else {
            continue;
        };
        let frozen = ASSETS.map(|asset| after.hlp_frozen(asset));
        if !owed && frozen != [false; 2] {
            continue;
        }
        // Accrual moves an index, and returns it to one on a side without debt.
        let index = [after.debt.base_borrow_index_nad, after.debt.quote_borrow_index_nad];
        // The prepared swap doesn't keep where its trade ends, so quote it again.
        // The trade pays the vaults' settlement rounding first and is priced on
        // the rest, `fee.reserve_credit`. A spot swap always settles the vaults'
        // funding now, so there is no second quote that carries it.
        let quote = after.dynamic_fee_pre_state(1).and_then(|state| {
            let (asset, amount) = (request.asset_in, prepared.quote.fee.reserve_credit);
            let inputs = after.preliminary_swap_inputs_for_state_at_time(asset, amount, 1, 0, state)?;
            let (start, mut quote) = after.prepare_current_hlp_quote(asset, amount, inputs, 0)?;
            apply_concentrated_hlp_recovery(&after, asset, start, None, &mut quote)?;
            Ok((start, quote))
        });
        let (start, quote) = quote.unwrap();
        assert_eq!(quote.gross_amount_out, prepared.quote.gross_amount_out);
        let bonus = quote.recovery.bonus_output;
        let trade = quote.integrated.executable;
        let end = trade.end;
        let kept = trade.curve.amount_out - u128::from(quote.gross_amount_out - bonus) * unit[1 - side];
        // Without a carry cover a vault's backing is its equity, and without
        // compounding junior's units do not change in a trade.
        let (own, equity) = (end.ownership_basis().unwrap(), (end.base_hlp_equity, end.quote_hlp_equity));
        let vaults = [after.base_hlp_vault, after.quote_hlp_vault];
        let active = [0, 1].map(|side| if frozen[side] { 0 } else { vaults[side].srlp_shares });
        let ordinary = market.base_side.shares.srlp_supply - active[0] - active[1];
        if owed {
            start_state(v, &after);
            traded(v, &after, start, &quote, side);
        }
        // The plan the trade installs, and what it was built from: the trade's end, marked at its end price,
        // and the book the ordinary shares hold there.
        let plan = prepared.concentrated_transition.clone().unwrap();
        let book = end.book_ordinary().unwrap();
        let input = rebuild_inputs(&after, &end, quote.end_price_e18).map(|mut input| {
            input.extend([book.0, book.1]);
            input
        });
        let Ok(settled) = prepared.finalize_state(&mut after, 1, 0, ProtocolAuctionSplit::default()) else {
            continue;
        };
        let Some(input) = input else {
            continue;
        };
        // The first settlement is checked at installation in PreparedSwap.
        // The final receipt also includes any adjustment to the installed book.
        for (i, receipt) in [settled.base_rebalance, settled.quote_rebalance].iter().enumerate() {
            let actual = [after.base_hlp_vault, after.quote_hlp_vault][i];
            let shares = i128::from(vaults[i].srlp_shares) + i128::from(receipt.srlp_mint_amount)
                - i128::from(receipt.srlp_burn_amount);
            let start = Debt::shares_to_debt(vaults[i].debt_shares, index[1-i]).unwrap();
            let end_debt = Debt::shares_to_debt(actual.debt_shares, index[1-i]).unwrap();
            assert_eq!(i128::from(actual.srlp_shares), shares);
            assert_eq!(end_debt as i128 - start as i128, receipt.debt_delta);
            assert_eq!(receipt.current_swap_fee_eligible_srlp_shares, vaults[i].srlp_shares);
        }
        let _ = (&kept, &own, &equity, ordinary);
        v.line("settled", &input, || Ok(rebuild_outputs(&plan)));
        v.installed(&after, None);
        market = after;
        if !owed {
            entries(v, &market, atoms);
            exits(v, &market, unit);
        }
    }
}

/// The quote behind a swap: where it starts, which curve it uses, and where it ends.
fn traded(
    v: &mut Vectors,
    market: &Market,
    start: IntegratedCurveState,
    quote: &ConcentratedIntegratedAmmQuote,
    side: usize,
) {
    let parameters = market.config.amm.concentrated_curve_parameters().unwrap();
    let curve = market.amm.concentrated_curve_cache;
    let kept = market.ordinary_curve_point_nad().unwrap();
    let from = if start.uses_book_hedge() {
        start.reconstructed_curve_point().unwrap().unwrap()
    } else {
        kept
    };
    let trade = quote.integrated.executable;
    let input = [
        parameters.peak_amplification_nad.into(),
        parameters.core_half_width_bps.into(),
        parameters.fade_width_bps.into(),
        market.current_curve_center_price_e18().unwrap(),
        curve.tail_liquidity,
        curve.concentrated_liquidity,
        kept.base_reserve,
        kept.quote_reserve,
        from.base_reserve,
        from.quote_reserve,
        side as u128,
        trade.curve.amount_in,
    ];
    v.line("hedged_trade", &input, || {
        let end = trade.pricing_end;
        Ok([trade.curve.amount_out, end.base_reserve, end.quote_reserve]
            .map(|value| value.to_string())
            .to_vec())
    });
}

/// Exits from both vaults, and what they leave in the pool.
fn exits(v: &mut Vectors, market: &Market, unit: [u128; 2]) {
    let parameters = market.config.amm.concentrated_curve_parameters().unwrap();
    let center = market.current_curve_center_price_e18().unwrap();
    let point = market.ordinary_curve_point_nad().unwrap();
    let curve = market.amm.concentrated_curve_cache;
    for (side, target) in [MarketAsset::Base, MarketAsset::Quote].into_iter().enumerate() {
        let vault = [market.base_hlp_vault, market.quote_hlp_vault][side];
        if market.hlp_frozen(target) || vault.holds_nothing() {
            continue;
        }
        let borrowed = target.opposite();
        let mut before = market.clone();
        // Trades leave a debt within an atom of its claim; interest moves it further.
        let grown = v.pick(&[0, 0, 1, 10, 100, 1_000]);
        let index = before.debt.borrow_index(borrowed);
        let index = index + index * grown / 10_000;
        match borrowed {
            MarketAsset::Base => before.debt.base_borrow_index_nad = index,
            MarketAsset::Quote => before.debt.quote_borrow_index_nad = index,
        }
        before.recognize_interest(borrowed).unwrap();
        let entered = if side == 0 {
            &mut before.base_hlp_vault
        } else {
            &mut before.quote_hlp_vault
        };
        entered.forfeited_hlp_supply += v.pick(&[0, 0, vault.hlp_supply / 7]);
        let vault = *entered;
        let part = v.near(u128::from(vault.hlp_supply) / 10, 9.0) as u64;
        let amount = v.pick(&[1, part, part, vault.hlp_supply]).clamp(1, vault.hlp_supply);
        let (redeemed, supply) = vault.exit_principal_shares(amount).unwrap();
        let reserve = |market: &Market, asset| u128::from(market.curve_reserve(asset).unwrap());
        let input = vec![
            vault.srlp_shares.into(),
            vault.debt_shares,
            index,
            redeemed.into(),
            supply.into(),
            amount.into(),
            reserve(&before, target),
            reserve(&before, borrowed),
            before.base_side.shares.srlp_supply.into(),
            unit[side],
            unit[1 - side],
            side as u128,
            parameters.peak_amplification_nad.into(),
            parameters.core_half_width_bps.into(),
            parameters.fade_width_bps.into(),
            center,
            point.base_reserve,
            point.quote_reserve,
            curve.tail_liquidity,
            curve.concentrated_liquidity,
        ];
        // Whether the pool has an ordinary book, where the exit exchanges its
        // residual at the mark, and the native spot there.
        let mark = |market: &Market| -> [u128; 2] {
            let book = market.integrated_curve_state_nad().and_then(|state| state.book_ordinary()).is_ok();
            let native = market
                .current_concentrated_curve_geometry()
                .ok()
                .flatten()
                .and_then(|geometry| geometry.spot_price_e18_prevalidated(point).ok())
                .unwrap_or(0);
            [u128::from(book), native]
        };
        let leave = |before: &Market| {
            assert_eq!(before.ordinary_curve_point_nad()?, point);
            assert_eq!(before.amm.concentrated_curve_cache, curve);
            let mut after = before.clone();
            let receipt = after.withdraw_single_sided(target, amount)?;
            let out = [
                receipt.srlp_amount.into(),
                receipt.debt_repaid.into(),
                receipt.target_amount_out.into(),
                receipt.forfeited_principal.into(),
                reserve(&after, target),
                reserve(&after, borrowed),
                after.base_side.shares.srlp_supply.into(),
            ];
            Ok(out.map(|value: u128| value.to_string()).to_vec())
        };
        v.line("exit", &[&input[..], &mark(&before)].concat(), || leave(&before));
        // The value of a receipt, which triggers stop-loss orders.
        if let Ok(value) = before.quote_hlp_withdrawal(target, amount) {
            vector!(v, "receipt_value", [value, amount],
                before.hlp_principal_nav_per_token_nad(target, amount)? => value => [value]);
        }

        // The same exit where an oracle guides the price.
        let lambda = v.pick(&[1, 3_000, 9_999]);
        let reference = v.near(center, 0.7).max(1);
        guide(&mut before, lambda, reference);
        let bounds = before
            .bounded_curve()
            .and_then(|curve| curve.unwrap().price_bounds_e18(point));
        if let Ok((low, high)) = bounds {
            v.line("guided_exit", &[&input[..], &mark(&before), &[low, high]].concat(), || leave(&before));
        }
    }
}

/// Lets an oracle's price guide the curve.
fn guide(market: &mut Market, lambda_bps: u16, price_e18: u128) {
    use crate::state::{OracleObservation, OraclePolicy, RuntimePricing};
    let policy = OraclePolicy {
        lambda_bps,
        adjustment_cap_nad: 2 * NAD,
        ..OraclePolicy::default()
    };
    let observation = OracleObservation {
        price_e18,
        ..OracleObservation::default()
    };
    market.oracle.policy = policy;
    market.oracle.runtime = RuntimePricing::bind(policy, observation);
    market.checkpoint_oracle_risk_depth(false).unwrap();
}

/// How far off its hedge each vault reads, and what a later deposit is charged and given.
fn entries(v: &mut Vectors, market: &Market, atoms: [u64; 2]) {
    for (side, target) in [MarketAsset::Base, MarketAsset::Quote].into_iter().enumerate() {
        let vault = |market: &Market| [market.base_hlp_vault, market.quote_hlp_vault][side];
        if market.hlp_frozen(target) || vault(market).holds_nothing() {
            continue;
        }
        let unit = |asset| market.normalize_amount(1, market.side(asset).asset_decimals).unwrap();
        // No longer recorded: `exposure`. Its last output is the residual
        // `recognized_hlp_residual_exposure` reads, whose tolerance was one debt
        // step (`hlp_debt_step_residual_nad`, removed). It now reads zero when
        // the vault's opposite exposure is within its settlement rounding
        // (`hlp_settlement_rounding_nad`), a different test on a different
        // quantity, and takes (market, target, valuation).
        #[cfg(any())]
        {
            let borrowed = target.opposite();
            let index = market.debt.borrow_index(borrowed);
            let prices = current_hlp_curve_prices(market).unwrap();
            let input = [
                hlp_full_underlying_amount(market, target, target).unwrap().into(),
                hlp_full_underlying_amount(market, target, borrowed).unwrap().into(),
                Debt::shares_to_debt(vault(market).debt_shares, index).unwrap(),
                unit(target),
                unit(borrowed),
                prices.base_in_quote_e18(),
                side as u128,
                index,
            ];
            v.line("exposure", &input, || {
                let valuation = current_hlp_valuation_with_prices(market, target, prices)?;
                let step = hlp_debt_step_residual_nad(market, target, prices)?;
                let read = recognized_hlp_residual_exposure(
                    valuation.ideal_delta,
                    valuation.nav_nad,
                    market.amount_decimals()?,
                    step,
                );
                let out = [
                    valuation.values.target_inventory_value_nad,
                    valuation.values.opposite_inventory_value_nad,
                    valuation.values.debt_value_nad,
                    valuation.ideal_delta.unsigned_abs(),
                    valuation.nav_nad,
                    read.unsigned_abs(),
                ];
                Ok(out.map(|value| value.to_string()).to_vec())
            });
        }

        let mut before = market.clone();
        if v.rng.gen_ratio(1, 2) {
            for (asset, atoms) in [MarketAsset::Base, MarketAsset::Quote].into_iter().zip(atoms) {
                let retained = atoms / v.pick(&[10, 100, 1_000]);
                let reserves = &mut before.side_mut(asset).reserves;
                reserves.protected_recenter_reserve += retained;
                reserves.cash_reserve += retained;
                reserves.live_reserve += u128::from(retained);
            }
        }
        let receipts = vault(&before).hlp_supply;
        let entered = if side == 0 {
            &mut before.base_hlp_vault
        } else {
            &mut before.quote_hlp_vault
        };
        entered.forfeited_hlp_supply += v.pick(&[0, 0, receipts / 7]);
        let (fee_base, fee_quote) = (v.pick(&[0, atoms[0] / 1_000]), v.pick(&[0, atoms[1] / 1_000]));
        // `DUSK_ENTRY_NO_FEES` leaves the waiting fees out (a diagnostic run).
        if setting("DUSK_ENTRY_NO_FEES").is_none() {
            entered.unallocated_base_swap_fee_amount += fee_base;
            entered.unallocated_quote_swap_fee_amount += fee_quote;
        }
        let deposit = atoms[side] / v.pick(&[10, 100, 1_000]) + 1;
        let mut after = before.clone();
        let Ok(receipt) = after.deposit_single_sided(target, deposit, 1) else {
            continue;
        };
        let prices = current_hlp_curve_prices(&before).unwrap();
        let retained = |market: &Market| market.side(target).reserves.protected_recenter_reserve;
        let premium = retained(&after) - retained(&before);
        if let Some((reserve, bucket)) = before.protected_recenter_value(target, false).unwrap() {
            v.line("premium", &[deposit.into(), bucket, reserve], || {
                Ok(vec![premium.to_string()])
            });
        }
        // The entry prices its receipts on the vault's exact value (`hlp_exact_nav`, in parts of a unit), before it
        // and after its own rebuild with the leftover that rebuild holds for the vault. Replay the deposit up to
        // that rebuild for the leftover, as `deposit_single_sided` runs it.
        let receipts_before = vault(&before).principal_supply().unwrap();
        if receipts_before == 0 || vault(&before).holds_nothing() {
            continue;
        }
        let precision = hlp_exact_nav_precision(&before).unwrap();
        let replay = || -> Result<(ConcentratedHlpTransition, u64, u64, u64)> {
            let mut m = before.clone();
            checkpoint_hlp_yield_from_srlp(&mut m, MarketAsset::Base)?;
            checkpoint_hlp_yield_from_srlp(&mut m, MarketAsset::Quote)?;
            // Compare the live and principal populations separately. The
            // waiting fees just checkpointed are the old cohort's entitlement.
            assert_eq!(vault(&m).unallocated_base_swap_fee_amount, vault(&after).unallocated_base_swap_fee_amount);
            assert_eq!(vault(&m).unallocated_quote_swap_fee_amount, vault(&after).unallocated_quote_swap_fee_amount);
            assert_eq!(vault(&m).hlp_supply + receipt.hlp_amount, vault(&after).hlp_supply);
            assert_eq!(vault(&m).principal_supply()? + receipt.hlp_amount, vault(&after).principal_supply()?);
            let premium = match m.protected_recenter_value(target, false)? {
                Some((reserve, bucket)) => {
                    u64::try_from(mul_div_ceil_u128(u128::from(deposit), bucket, reserve + bucket)?).unwrap()
                }
                None => 0,
            };
            let rounding = m.entry_rounding(target, prices)?;
            let backing = (deposit - premium).saturating_sub(rounding.total());
            m.pay_settlement_rounding(target, rounding)?;
            m.lock_protected_recenter_reserve(target, premium)?;
            let mut end = m.integrated_curve_state_nad()?;
            let value = m.normalize_amount(u128::from(backing), m.side(target).asset_decimals)?;
            match target {
                MarketAsset::Base => end.base_hlp_equity += value,
                MarketAsset::Quote => end.quote_hlp_equity += value,
            }
            m.side_mut(target).credit_reserve(backing, true)?;
            let plan = prepare_concentrated_hlp_transition_from_end(&m, end, false, prices.base_in_quote_e18(), 0, 0)?;
            Ok((plan, premium, rounding.total(), backing))
        };
        let Ok((plan, premium, rounding, backing)) = replay() else {
            continue;
        };
        let left = if side == 0 { plan.base_leftover } else { plan.quote_leftover };
        assert_eq!(vault(&after).srlp_shares, if side == 0 { plan.final_base_srlp_shares } else { plan.final_quote_srlp_shares });
        let nav_before = hlp_exact_nav(&before, target, prices).unwrap();
        let nav_after = u128::from(left) * unit(target) * precision + hlp_exact_nav(&after, target, prices).unwrap();
        let fees = [
            (MarketAsset::Base, vault(&after).unallocated_base_swap_fee_amount),
            (MarketAsset::Quote, vault(&after).unallocated_quote_swap_fee_amount),
        ]
        .map(|(asset, amount)| asset_value_in_target_nad_with_prices(&after, prices, asset, amount, target).unwrap());
        let borrowed = target.opposite();
        // Compare an independent valuation of both snapshots. The second snapshot is
        // observed, not predicted. The mint calculation takes no NAV or backing input.
        let (reserve, bucket) = before.protected_recenter_value(target, false).unwrap().unwrap_or((1, 0));
        let mut input = vec![
            side as u128, prices.base_in_quote_e18(), unit(target), unit(borrowed), precision,
            deposit.into(), bucket, reserve, rounding.into(), left.into(), receipts.into(), receipts_before.into(),
            vault(&after).unallocated_base_swap_fee_amount.into(), vault(&after).unallocated_quote_swap_fee_amount.into(),
        ];
        for snapshot in [&before, &after] {
            input.extend([
                u128::from(snapshot.curve_reserve(target).unwrap()), u128::from(snapshot.curve_reserve(borrowed).unwrap()),
                u128::from(snapshot.base_side.shares.srlp_supply), u128::from(vault(snapshot).srlp_shares),
                vault(snapshot).debt_shares, snapshot.debt.borrow_index(borrowed),
            ]);
        }
        v.line("entry_v2", &input, || {
            let out = [u128::from(premium), u128::from(backing), nav_before, nav_after,
                fees[0] + fees[1], u128::from(receipt.hlp_amount)];
            Ok(out.map(|amount| amount.to_string()).to_vec())
        });
    }
}
