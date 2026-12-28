// Default to the approved verified gross rule. Strict gross is a diagnostic.
// The equal-net run must never use either adjustment.
fn verify_charges() -> bool {
    std::env::var("PI_STRICT_GROSS").as_deref() != Ok("1") && std::env::var("PI_EQUAL_NET").as_deref() != Ok("1")
}

fn balanced(p: Probe, q: Q) -> bool {
    q.bonus == 0
        && q.net.checked_add(q.fee).and_then(|x| x.checked_add(q.rounding)) == Some(p.amount)
        && q.base_fee
            .checked_add(q.volatility)
            .and_then(|x| x.checked_add(q.divergence))
            == Some(q.fee)
}

fn common_frame(m: &Market, n: &Market, b: Q, a: Q) -> bool {
    let (v, w) = (view(m), view(n));
    v.spot.is_some()
        && v.spot == w.spot
        && v.center == w.center
        && v.params == w.params
        && v.oracle_price == w.oracle_price
        && m.oracle.policy == n.oracle.policy
        && m.config.amm == n.config.amm
        && m.config.swap_fee_bps == n.config.swap_fee_bps
        && m.config.divergence_fee_share_cap_bps == n.config.divergence_fee_share_cap_bps
        && m.base_side.asset_decimals == n.base_side.asset_decimals
        && m.quote_side.asset_decimals == n.quote_side.asset_decimals
        && b.slot == a.slot
        && b.base_fee == a.base_fee
        && b.volatility == a.volatility
}

// One unfrozen hLP, paid in its own mint, a single settlement, no protocol
// cut. Reconstruct eligibility from the mint and slot balances independently
// of the implementation's fee split. Both the actual debit and the lower bound
// on the fee earned by the vault must be reproduced.
fn single_charge(m: &Market, p: Probe, q: Q) -> Option<u64> {
    let (own, other) = match p.asset_in {
        MarketAsset::Base => (&m.base_hlp_vault, &m.quote_hlp_vault),
        MarketAsset::Quote => (&m.quote_hlp_vault, &m.base_hlp_vault),
    };
    if own.srlp_shares == 0
        || own.hlp_supply == 0
        || other.srlp_shares != 0
        || m.hlp_frozen(p.asset_in)
        || q.volatility != 0
        || q.divergence != 0
    {
        return None;
    }
    let shares = if q.slot == own.fee_slot && own.hlp_supply > own.fee_slot_supply {
        u64::try_from(u128::from(own.srlp_shares) * u128::from(own.fee_slot_supply) / u128::from(own.hlp_supply))
            .ok()?
    } else {
        own.srlp_shares
    };
    let junior = &m.side(p.asset_in).fees.junior;
    let ledger = &m.base_side.shares;
    let eligible = ledger
        .srlp_supply
        .checked_sub(ledger.forfeited_srlp_supply)?
        .checked_sub(own.srlp_shares.checked_sub(shares)?)?
        .checked_sub(junior.reserve_shares)?;
    if shares == 0 || shares > eligible || shares > own.srlp_shares {
        return None;
    }
    let unit = atom_nad(m, p.asset_in);
    let owed = (unit + 3).div_ceil(unit);
    let fee = |gross: u128| (gross * u128::from(m.config.swap_fee_bps)).div_ceil(10000);
    if fee(u128::from(p.amount.checked_sub(q.rounding)?)) != u128::from(q.base_fee) {
        return None;
    }
    let retained = if junior.initialized {
        10000u128.checked_sub(junior.income_share_bps.into())?
    } else {
        10000
    };
    let senior = fee(u128::from(p.amount).checked_sub(owed)?) * retained / 10000;
    let earned = senior.checked_mul(shares.into())? / u128::from(eligible);
    owed.saturating_sub(earned).try_into().ok()
}

// Prove the changed input is entirely explained by the rebuild. Replay each
// net amount on both books and require EXACT output equality for both pairs.
// The solver allowance only applies across DIFFERENT net inputs.
fn guided_charge(m: &Market, n: &Market, p: Probe, b: Q, a: Q, tol: u64) -> bool {
    if !balanced(p, b)
        || !balanced(p, a)
        || !common_frame(m, n, b, a)
        || m.oracle.policy.lambda_bps == 0
        || m.base_side.shares.srlp_supply != n.base_side.shares.srlp_supply
        || m.base_side.shares.forfeited_srlp_supply >= n.base_side.shares.forfeited_srlp_supply
        || m.base_hlp_vault.srlp_shares != n.base_hlp_vault.srlp_shares
        || m.quote_hlp_vault.srlp_shares != n.quote_hlp_vault.srlp_shares
        || b.fee != a.fee
        || b.net.abs_diff(a.net) != 1
        || b.rounding.abs_diff(a.rounding) != 1
        || single_charge(m, p, b) != Some(b.rounding)
        || single_charge(n, p, a) != Some(a.rounding)
    {
        return false;
    }
    let (v, w) = (view(m), view(n));
    if v.cache != w.cache
        || v.point != w.point
        || v.inventory != w.inventory
        || b.out.abs_diff(a.out) > tol.saturating_add(certificate_tolerance(m, &v, p))
    {
        return false;
    }
    let cross = |market: &Market, charge: Q, target: Q| {
        let amount = target.net.checked_add(charge.fee)?.checked_add(charge.rounding)?;
        let trade = Probe { amount, ..p };
        let q = quote(market, target.slot, trade)?;
        (balanced(trade, q)
            && q.net == target.net
            && q.out == target.out
            && q.fee == charge.fee
            && q.rounding == charge.rounding
            && single_charge(market, trade, q) == Some(q.rounding))
        .then_some(())
    };
    cross(m, b, a).is_some() && cross(n, a, b).is_some()
}

// Independent rational calculation, with checked arithmetic. No reuse of the
// fixed-point potential helper or swap output. Only handle the uncapped branch
// for a native constant-product market with integral coefficient and no vaults.
fn native_charge(m: &Market, p: Probe, q: Q, compare_net: u64) -> Option<(u128, u128)> {
    if !balanced(p, q)
        || q.rounding != 0
        || m.oracle.policy.lambda_bps != 0
        || m.base_hlp_vault.srlp_shares != 0
        || m.quote_hlp_vault.srlp_shares != 0
        || m.config.amm.peak_amplification_nad != NAD
    {
        return None;
    }
    let c = m.config.amm.divergence_fee_coefficient_nad;
    if c == 0 || c % NAD != 0 {
        return None;
    }
    let k = 4 * u128::from(c / NAD);
    let point = m.ordinary_curve_point_nad().ok()?;
    let center = m
        .amm
        .concentrated_curve_cache
        .center_point_with_geometry(
            m.current_curve_center_price_e18().ok()?,
            m.current_concentrated_curve_geometry().ok()??,
        )
        .ok()?;
    let (x, y, mid) = match p.asset_in {
        MarketAsset::Base => (point.base_reserve, point.quote_reserve, center.base_reserve),
        MarketAsset::Quote => (point.quote_reserve, point.base_reserve, center.quote_reserve),
    };
    let (unit, out_unit) = (atom_nad(m, p.asset_in), atom_nad(m, p.asset_in.opposite()));
    let reserve = x / unit;
    let mid = mid / unit;
    let start = reserve.checked_sub(mid)?;
    let end = start.checked_add(u128::from(q.net.checked_add(q.divergence)?))?;
    let cap = u128::from(m.config.divergence_fee_share_cap_bps);
    // F'(u) <= 4*c*(u/mid)^2. Require room even under the smaller
    // share cap, before conversion to the marginal rate.
    if k.checked_mul(end.checked_pow(2)?)?.checked_mul(10000)? >= cap.checked_mul(mid.checked_pow(2)?)? {
        return None;
    }
    let potential = |u: u128| {
        let num = k.checked_mul(u.checked_pow(3)?)?;
        let den = 3u128.checked_mul(mid)?.checked_mul(mid.checked_add(u)?)?;
        let whole = num.checked_div(den)?;
        let micro = whole
            .checked_mul(1000000)?
            .checked_add((num % den).checked_mul(1000000)? / den)?;
        Some((whole, micro))
    };
    let (lo, lo_micro) = potential(start)?;
    let (hi, hi_micro) = potential(end)?;
    let out = |net: u64| {
        let dx = u128::from(net).checked_mul(unit)?;
        y.checked_mul(dx)?
            .checked_div(x.checked_add(dx)?)?
            .checked_div(out_unit)
    };
    if hi.checked_sub(lo)? != u128::from(q.divergence) || out(q.net)? != u128::from(q.out) {
        return None;
    }
    Some((hi_micro.checked_sub(lo_micro)?, out(compare_net)?))
}

fn fee_floor(m: &Market, n: &Market, p: Probe, b: Q, a: Q) -> bool {
    if !common_frame(m, n, b, a)
        || b.divergence.checked_sub(1) != Some(a.divergence)
        || b.net.checked_add(1) != Some(a.net)
    {
        return false;
    }
    let (v, w) = (view(m), view(n));
    if w.point.base_reserve > v.point.base_reserve || w.point.quote_reserve > v.point.quote_reserve {
        return false;
    }
    let Some((pre, pre_out)) = native_charge(m, p, b, b.net) else {
        return false;
    };
    let Some((post, post_out)) = native_charge(n, p, a, b.net) else {
        return false;
    };
    // Two endpoint differences can each be off by less than a millionth.
    // Disallow even an ambiguous reduction in the unrounded fee.
    let Some((_, pre_at_larger_net)) = native_charge(m, p, b, a.net) else {
        return false;
    };
    post > pre.saturating_add(2) && post_out <= pre_out && u128::from(a.out) <= pre_at_larger_net
}
