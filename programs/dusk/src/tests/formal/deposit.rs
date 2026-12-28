use super::*;
use crate::{
    constants::{MARKET_LAYOUT_VERSION, MIN_HALF_LIFE_MS, NAD},
    state::{AmmConfig, OracleObservation, OraclePolicy, RuntimePricing},
};

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::deposit -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn deposit() {
    let mut v = Vectors::new("deposit");
    for _ in 0..2_000 * v.scale {
        first(&mut v);
        if let Some(market) = pool(&mut v) {
            later(&mut v, &market);
            leave(&mut v, &market);
            archived(&mut v, market.clone());
            seed(&mut v, market);
        }
        burned(&mut v);
        frozen(&mut v);
    }
}

const SIDES: [MarketAsset; 2] = [MarketAsset::Base, MarketAsset::Quote];

fn empty(decimals: [u8; 2]) -> Market {
    let mut market = Market {
        version: MARKET_LAYOUT_VERSION,
        ..Market::default()
    };
    (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
    market
}

/// Curve units in an atom of each token.
fn units(market: &Market) -> [u128; 2] {
    SIDES.map(|asset| market.normalize_amount(1, market.side(asset).asset_decimals).unwrap())
}

fn first(v: &mut Vectors) {
    let mut market = empty([0, 1].map(|_| v.pick(&[0, 2, 6, 6, 8, 9, 18])));
    let unit = units(&market);
    let bits = v.pick(&[12, 24, 40, 64]);
    let caps = [v.small(bits).max(1), v.small(64).max(1)];
    let ratio = mul_div_u128(
        u128::from(caps[1]) * unit[1],
        PRICE_SCALE,
        u128::from(caps[0]) * unit[0],
    )
    .unwrap_or(0);
    let spread = v.pick(&[0.0, 1e-4, 2e-3, 2e-2, 1.0]);
    let (near, free) = (v.near(ratio, spread), v.int(105));
    let price = v.pick(&[near, near, near, free]).max(1);
    let kind = v.pick(&[0, 1, 2]);
    match kind {
        0 => market.amm.launch_reference_price_e18 = price,
        1 => {
            market.oracle.policy = OraclePolicy {
                lambda_bps: 5_000,
                ..OraclePolicy::default()
            };
            market.oracle.runtime = RuntimePricing::bind(
                market.oracle.policy,
                OracleObservation {
                    price_e18: price,
                    ..OracleObservation::default()
                },
            );
        }
        _ => {}
    }
    vector!(v, "first_deposit", [kind, price, unit[0], unit[1], u128::from(caps[0]), u128::from(caps[1])],
    {
        let quoted = market.preview_add_liquidity(caps[0], caps[1])?;
        let paid = market.add_liquidity(quoted.base_reserve_credit, quoted.quote_reserve_credit)?;
        require!(same(&quoted, &paid), ErrorCode::BrokenInvariant);
        (paid, market.tranches)
    } => (paid, junior) => [
        paid.base_reserve_credit, paid.quote_reserve_credit, paid.srlp_amount, paid.srlp_supply,
        junior.junior_reserve_shares, junior.junior_receipt_supply, junior.permanent_receipts,
    ]);
}

fn same(a: &AddLiquidityReceipt, b: &AddLiquidityReceipt) -> bool {
    [a, b]
        .map(|r| {
            (
                r.base_reserve_credit,
                r.quote_reserve_credit,
                r.srlp_amount,
                r.srlp_supply,
            )
        })
        .windows(2)
        .all(|w| w[0] == w[1])
}

/// A pool that holds shares, credited interest and sometimes a retained surcharge.
fn pool(v: &mut Vectors) -> Option<Market> {
    let mut market = empty([0, 1].map(|_| v.pick(&[0, 2, 6, 6, 9])));
    let bits = v.pick(&[10, 30, 50]);
    let reserves = [0, 1].map(|_| 1 + v.small(bits));
    let root = (reserves[0] as f64 * reserves[1] as f64).sqrt() as u128 + 1_001;
    let supply = v.near(root, 2.0).max(1_001) as u64;
    for (side, atoms) in [
        (&mut market.base_side, reserves[0]),
        (&mut market.quote_side, reserves[1]),
    ] {
        let near = v.near(atoms.into(), 1.0) as u64;
        let credited = v.pick(&[0, 0, near / 10]);
        side.reserves.live_reserve = u128::from(atoms) + u128::from(credited);
        side.reserves.cash_reserve = v.pick(&[atoms, atoms, near]);
        side.fees.ledger.credited = credited.into();
        side.shares.srlp_supply = supply;
        side.reserves.protected_recenter_reserve = v.pick(&[0, 0, 1, near / 50, near]);
    }
    if v.rng.gen() {
        let (amplification, core, fade) = v.pick(&[(1, 0, 0), (4, 100, 0), (4, 100, 400)]);
        market.config.amm = AmmConfig {
            peak_amplification_nad: amplification * NAD,
            core_half_width_bps: core,
            fade_width_bps: fade,
            center_ema_half_life_ms: MIN_HALF_LIFE_MS,
            volatility_half_life_ms: MIN_HALF_LIFE_MS,
            ..AmmConfig::default()
        };
        market.prepare_amm_for_swap(0).ok()?;
    }
    Some(market)
}

/// The price a deposit values the pool at, and the pool as the models read it.
fn state(market: &Market) -> Option<Vec<u128>> {
    let reserves = market.curve_reserves_nad().ok()?;
    let spot = market.current_concentrated_spot_price_e18().ok()?;
    let price = match spot {
        Some(price) => price,
        None => mul_div_u128(reserves.quote, PRICE_SCALE, reserves.base).ok()?,
    };
    let unit = units(market);
    let [base, quote] = SIDES.map(|asset| u128::from(market.curve_reserve(asset).unwrap()));
    let [waiting_base, waiting_quote] =
        SIDES.map(|asset| u128::from(market.side(asset).reserves.protected_recenter_reserve));
    let supply = market.base_side.shares.srlp_supply;
    Some(vec![
        price,
        unit[0],
        unit[1],
        base,
        quote,
        supply.into(),
        waiting_base,
        waiting_quote,
    ])
}

fn later(v: &mut Vectors, market: &Market) {
    let Some(state) = state(market) else { return };
    let part = v.near(1 << 30, 12.0);
    let caps = [state[3], state[4]].map(|reserve| {
        let share = mul_div_u128(reserve, part, 1 << 34).unwrap();
        let (near, tiny) = (v.near(share, 0.1), v.small(6).into());
        v.pick(&[share, near, near, tiny]) as u64
    });
    let input: Vec<u128> = state.iter().copied().chain(caps.map(u128::from)).collect();
    v.line("deposit", &input, || {
        let quoted = market.preview_add_liquidity(caps[0], caps[1])?;
        let mut next = market.clone();
        let paid = next.add_liquidity(quoted.base_reserve_credit, quoted.quote_reserve_credit)?;
        require!(same(&quoted, &paid), ErrorCode::BrokenInvariant);
        let [base, quote] = [
            next.curve_reserve(MarketAsset::Base)?,
            next.curve_reserve(MarketAsset::Quote)?,
        ];
        Ok([
            quoted.base_reserve_credit,
            quoted.quote_reserve_credit,
            quoted.srlp_amount,
            next.quote_side.shares.srlp_supply,
            base,
            quote,
        ]
        .map(|n| n.to_string())
        .to_vec())
    });
}

fn leave(v: &mut Vectors, market: &Market) {
    let supply = market.base_side.shares.srlp_supply;
    let near = v.near(u128::from(supply) / 4, 2.0) as u64;
    let shares = v.pick(&[near, near, 1, supply - 1_000, supply, supply + 1]);
    let [base, quote] = SIDES.map(|asset| market.curve_reserve(asset).unwrap());
    let cash = SIDES.map(|asset| market.side(asset).reserves.cash_reserve);
    vector!(v, "withdraw_liquidity_v2", [base, quote, supply, shares, cash[0], cash[1],
        market.base_side.fees.ledger.credited, market.quote_side.fees.ledger.credited],
        {
            let mut next = market.clone();
            let out = next.remove_liquidity(shares)?;
            (out, next.curve_reserve(MarketAsset::Base)?, next.curve_reserve(MarketAsset::Quote)?)
        } => (out, base, quote) => [out.base_amount_out, out.quote_amount_out, out.srlp_supply, base, quote]);
}

/// The junior seed's own income, reinvested.
fn seed(v: &mut Vectors, mut market: Market) {
    let Some(state) = state(&market) else { return };
    let supply = state[5] as u64;
    let backing = (v.near(u128::from(supply) / 8, 2.0) as u64).min(supply);
    let receipts = (v.near(backing.into(), 2.0) as u64).max(1);
    let (backing, receipts, generation) = v.pick(&[(backing, receipts, 0), (backing, receipts, 0), (0, 0, 1)]);
    let permanent = v.small(63).min(receipts);
    market.tranches.junior_reserve_shares = backing;
    market.tranches.junior_receipt_supply = receipts;
    market.tranches.permanent_receipts = permanent;
    market.tranches.generation = generation;
    market.synchronize_tranche_income();
    let part = v.near(1 << 30, 8.0);
    let amounts = [state[3], state[4]].map(|reserve| {
        let share = mul_div_u128(reserve, part, 1 << 34).unwrap();
        let near = v.near(share, 0.5);
        v.pick(&[share, near]) as u64
    });
    for (side, amount) in [
        (&mut market.base_side, amounts[0]),
        (&mut market.quote_side, amounts[1]),
    ] {
        side.fees.junior.seed_swap_amount = amount;
        side.fees.swap_fee_liability = amount;
        side.fees.swap_fee_custody_balance = amount;
    }
    // An initialized curve can also have a zero reference. Record its flag separately.
    let near = v.near(state[0], 1e-4);
    let reference = if market.amm.initialized {
        v.pick(&[market.amm.price_ema_e18, near])
    } else {
        0
    };
    market.amm.price_ema_e18 = reference;
    let junior = [backing, receipts, permanent, generation].map(u128::from);
    let input: Vec<u128> = state
        .into_iter()
        .chain(amounts.map(u128::from))
        .chain(junior)
        .chain([reference, u128::from(market.amm.initialized)])
        .collect();
    v.line("seed_compound_v2", &input, || {
        let paid = market.compound_junior_seed()?;
        let junior = market.tranches;
        let left = [&market.base_side, &market.quote_side].map(|side| side.fees.junior.seed_swap_amount);
        Ok([
            paid.base_reserve_credit,
            paid.quote_reserve_credit,
            paid.srlp_amount,
            paid.srlp_supply,
            left[0],
            left[1],
            junior.junior_reserve_shares,
            junior.junior_receipt_supply,
            junior.permanent_receipts,
        ]
        .map(|n| n.to_string())
        .to_vec())
    });
}

/// A hollow generation's shares, redeemed for the receipts that remain on it.
fn archived(v: &mut Vectors, mut market: Market) {
    let Some(state) = state(&market) else { return };
    if !market.amm.initialized {
        return;
    }
    let (spot, supply) = (state[0], state[5] as u64);
    let backing = (v.near(u128::from(supply) / 16, 3.0) as u64).min(supply - 1_000);
    let receipts = v.near(u128::from(backing) * 1_200, 0.5).clamp(1, u64::MAX.into()) as u64;
    market.tranches.junior_reserve_shares = backing;
    market.tranches.junior_receipt_supply = receipts;
    market.config.settlement_divergence_bps = v.pick(&[20, 300]);
    market.risk.base_price_ema_e18 = v.near(spot, 0.03).max(1);
    let before = [v.rng.gen::<u64>(), v.rng.gen::<u64>()];
    market.base_side.fees.junior.swap_remainder = before[0];
    market.quote_side.fees.junior.swap_remainder = before[1];
    let Ok(risk) = market.current_risk() else { return };
    let cash = SIDES.map(|asset| market.side(asset).reserves.cash_reserve);
    let input = [
        spot,
        risk.base_price_ema_e18,
        market.config.settlement_divergence_bps.into(),
        state[3],
        state[4],
        supply.into(),
        cash[0].into(),
        cash[1].into(),
        backing.into(),
        receipts.into(),
        before[0].into(),
        before[1].into(),
    ];
    v.line("archive_residual", &input, || {
        let paid = market.settle_junior_archive_residual(None)?;
        require!(paid == backing, ErrorCode::BrokenInvariant);
        let mut out = vec![market.base_side.shares.srlp_supply.to_string()];
        for asset in SIDES {
            let junior = market.side(asset).fees.junior;
            out.push(market.curve_reserve(asset)?.to_string());
            out.push(junior.swap_growth_q64.to_string());
            out.push(junior.swap_remainder.to_string());
        }
        Ok(out)
    });
}

fn burned(v: &mut Vectors) {
    let mut market = empty([6, 6]);
    let (junior, forfeited) = (v.small(50), v.small(50));
    let live = v.small(60);
    let lost = v.small(50);
    let supply = v.pick(&[
        0,
        live + 1_000 + junior + forfeited,
        live + 1_000 + junior + forfeited + lost,
        live,
    ]);
    for side in [&mut market.base_side, &mut market.quote_side] {
        side.shares.srlp_supply = supply;
        side.shares.forfeited_srlp_supply = forfeited.min(supply);
    }
    market.tranches.junior_reserve_shares = junior;
    let forfeited = forfeited.min(supply);
    vector!(v, "direct_burn", [supply, live, junior, forfeited],
        {
            market.reconcile_live_srlp_supply(live)?;
            [&market.base_side, &market.quote_side].map(|side| side.shares.forfeited_srlp_supply)
        } => after => [after[0], after[1]]);
}

/// The offsets that hold a frozen vault's price while ordinary shares come and go.
fn frozen(v: &mut Vectors) {
    let mut market = empty([0, 1].map(|_| v.pick(&[0, 2, 6, 6, 9])));
    let unit = units(&market);
    let bits = v.pick(&[20, 45]);
    let reserves = [0, 1].map(|_| 1 + v.small(bits));
    let ordinary = 1_000 + v.small(bits);
    let shares = [0, 1].map(|_| v.small(bits));
    let supply = ordinary + shares[0] + shares[1];
    for (side, atoms) in [
        (&mut market.base_side, reserves[0]),
        (&mut market.quote_side, reserves[1]),
    ] {
        side.reserves.live_reserve = atoms.into();
        side.shares.srlp_supply = supply;
    }
    let near = v.near(ordinary.into(), 1.0) as u64;
    let before = v.pick(&[ordinary, near, near, 0]);
    market.amm.frozen_hlp_mask = v.pick(&[1, 2, 3]);
    (market.base_hlp_vault.srlp_shares, market.quote_hlp_vault.srlp_shares) = (shares[0], shares[1]);
    let live = [reserves[1], reserves[0]].map(|reserve| v.near(u128::from(reserve) / 4, 2.0) as u64);
    market.base_hlp_vault.quote_hlp_live_reserve = live[0];
    market.quote_hlp_vault.base_hlp_live_reserve = live[1];
    let mut offset = |side: usize| {
        let near = v.near(u128::from(reserves[side]) * unit[side] / 4, 3.0) as i128;
        let free = v.signed(90);
        v.pick(&[0, -near, -near, near, free])
    };
    let offsets = [offset(0), offset(1), offset(0), offset(1)];
    let amm = &mut market.amm;
    amm.frozen_base_vault_base_offset_nad = offsets[0];
    amm.frozen_base_vault_quote_offset_nad = offsets[1];
    amm.frozen_quote_vault_base_offset_nad = offsets[2];
    amm.frozen_quote_vault_quote_offset_nad = offsets[3];
    for (i, (vault, side)) in [(0, 0), (0, 1), (1, 0), (1, 1)].into_iter().enumerate() {
        if market.amm.frozen_hlp_mask & (1 << vault) == 0 {
            continue;
        }
        let live = if vault == side {
            0
        } else {
            u128::from(live[vault]) * unit[side]
        };
        let input = [
            offsets[i].to_string(),
            live.to_string(),
            (u128::from(reserves[side]) * unit[side]).to_string(),
            shares[vault].to_string(),
            supply.to_string(),
            before.to_string(),
            ordinary.to_string(),
        ];
        v.line("carve_out", &input, || {
            let mut next = market.clone();
            next.scale_frozen_hlp_carve_out(before + shares[0] + shares[1])?;
            let amm = next.amm;
            Ok(vec![[
                amm.frozen_base_vault_base_offset_nad,
                amm.frozen_base_vault_quote_offset_nad,
                amm.frozen_quote_vault_base_offset_nad,
                amm.frozen_quote_vault_quote_offset_nad,
            ][i]
                .to_string()])
        });
    }
}
