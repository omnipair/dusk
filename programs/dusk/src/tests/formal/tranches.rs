use super::*;
use crate::{
    constants::{MARKET_LAYOUT_VERSION, NAD, PRICE_SCALE},
    math::mul_div_u128,
    state::{JuniorExitConfig, JuniorExitTicket, Market, MarketAsset},
};

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::tranches -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn tranches() {
    let mut v = Vectors::new("tranches");
    for _ in 0..2_000 * v.scale {
        let total = v.small(63);
        let junior = v.near(u128::from(total) / 8, 2.0).min(total.into()) as u64;
        let receipts = v.near(junior.into(), 3.0).clamp(1, u128::from(u64::MAX / 2)) as u64;
        let value = v.int(120);
        let excess = v.near(value / u128::from(total).max(1), 2.0);
        let capital = TrancheCapital {
            junior_reserve_shares: junior,
            junior_receipt_supply: receipts,
            queued_receipts: receipts,
            overburned_loss_value: v.pick(&[0, excess, excess]),
            ..TrancheCapital::default()
        };
        let fields = [
            u128::from(total),
            junior.into(),
            receipts.into(),
            capital.overburned_loss_value,
            value,
        ];
        let (small, large) = (v.near(excess, 3.0), v.near(value / 10, 3.0));
        for loss in [small, large, value] {
            v.line(
                "absorb_loss",
                &[fields[0], fields[1], fields[2], fields[3], fields[4], loss],
                || {
                    let (mut next, mut left) = (capital, total);
                    let out = next.absorb_loss(value, loss, &mut left)?;
                    Ok([
                        u128::from(left),
                        next.junior_reserve_shares.into(),
                        next.overburned_loss_value,
                        out.reserve_shares_burned.into(),
                        out.junior_value_before,
                        out.senior_loss_value,
                    ]
                    .map(|n| n.to_string())
                    .to_vec())
                },
            );
        }
        let entering = v.near(u128::from(total) / 20, 4.0) as u64;
        v.line(
            "junior_enter",
            &[fields[0], fields[1], fields[2], entering.into()],
            || {
                let mut next = capital;
                let issued = next.enter(entering, total)?;
                Ok([issued, next.junior_reserve_shares, next.junior_receipt_supply]
                    .map(|n| n.to_string())
                    .to_vec())
            },
        );
        let leaving = v.near(u128::from(receipts) / 4, 3.0) as u64;
        v.line("junior_exit", &[fields[1], fields[2], leaving.into()], || {
            let mut next = capital;
            let shares = next.convert_queued(leaving)?;
            Ok([shares, next.junior_reserve_shares, next.junior_receipt_supply]
                .map(|n| n.to_string())
                .to_vec())
        });
        life(&mut v, &capital, total);
        clock(&mut v);
        loss(&mut v);
        rate_inputs(&mut v);
    }
}

/// Requests, first entries, seed entries, archiving and direct burns of junior receipts.
fn life(v: &mut Vectors, capital: &TrancheCapital, total: u64) {
    let (backing, receipts) = (capital.junior_reserve_shares, capital.junior_receipt_supply);
    let permanent = v.near(u128::from(receipts) / 8, 4.0).min(receipts.into()) as u64;
    let queued = v
        .near(u128::from(receipts) / 8, 4.0)
        .min(u128::from(receipts - permanent)) as u64;
    let capital = TrancheCapital {
        permanent_receipts: permanent,
        queued_receipts: queued,
        ..*capital
    };
    let state = [backing, receipts, permanent, queued];
    let free = receipts - permanent - queued;
    let (tiny, near) = (v.small(9), v.near(free.into(), 0.5) as u64);
    let leaving = v.pick(&[tiny, near, free, 0]);
    vector!(v, "exit_request", [state[0], state[1], state[2], state[3], leaving],
        {
            let (mut next, mut ticket) = (capital, JuniorExitTicket::default());
            let fee = ticket.request(&mut next, &JuniorExitConfig::default(), leaving, 7)?;
            (fee, ticket.receipts, next)
        } => (fee, waiting, next) => [fee, waiting, next.permanent_receipts, next.queued_receipts]);
    let entering = v.pick(&[1_000, 1_001, near]);
    vector!(v, "junior_first_entry", [entering, total],
        {
            let mut next = TrancheCapital { generation: 1, ..TrancheCapital::default() };
            (next.enter(entering, total)?, next)
        } => (out, next) => [out, next.junior_reserve_shares, next.junior_receipt_supply, next.permanent_receipts]);
    let small = v.small(12);
    let growing = v.pick(&[small, near]);
    for state in [state, [0; 4]] {
        vector!(v, "seed_entry", [state[0], state[1], state[2], state[3], growing, total],
        {
            let mut next = TrancheCapital {
                junior_reserve_shares: state[0],
                junior_receipt_supply: state[1],
                permanent_receipts: state[2],
                queued_receipts: state[3],
                ..TrancheCapital::default()
            };
            (next.enter_permanent(growing, total)?, next)
        } => (issued, next) => [
            issued, next.junior_reserve_shares, next.junior_receipt_supply, next.permanent_receipts,
            u64::from(next.opening_receipt_padding),
        ]);
    }
    let hollow = v.near(u128::from(receipts) / 1_000, 1.0) as u64;
    let thin = v.near((u128::from(receipts) * u128::from(total)) >> 64, 1.0) as u64;
    let (backing, padding) = (v.pick(&[backing, hollow, thin, 0]), v.pick(&[0, 0, 1, 500, 999]));
    vector!(v, "archivable", [backing, receipts, u64::from(padding), total],
        TrancheCapital {
            junior_reserve_shares: backing,
            junior_receipt_supply: receipts,
            opening_receipt_padding: padding,
            ..TrancheCapital::default()
        }
        .archivable(total)? => out => [u8::from(out)]);
    let live = v.pick(&[free, free / 2, near]);
    vector!(v, "junior_burn", [state[0], state[1], state[2], state[3], live],
        {
            let mut market = Market { tranches: capital, ..Market::default() };
            market.reconcile_junior_receipts(live)?;
            market.tranches.permanent_receipts
        } => out => [out]);
}

/// The count of restricted slots, and the window it extends.
fn clock(v: &mut Vectors) {
    let slot = 1 + v.small(40);
    let (counted, before) = (v.small(30), v.small(40).min(slot + 1));
    let since = v.pick(&[0, before]);
    let active = v.rng.gen::<bool>();
    let later = slot + v.small(30);
    let mut market = Market::default();
    (market.tranches.restricted_slots, market.tranches.restricted_since) = (counted, since);
    if active {
        market.amm.frozen_hlp_mask = 1;
        market.base_hlp_vault.debt_shares = 1;
    }
    vector!(v, "restriction", [counted, since, u64::from(active), slot, later],
        {
            let mut next = market.clone();
            next.sync_junior_restriction(slot)?;
            (market.tranches.restricted_slots_at(slot)?, next.tranches.restricted_slots_at(later)?)
        } => (now, then) => [now, then]);
    let (ready, window) = (1 + v.small(30), 1 + v.small(20));
    let near = v.near(u128::from(window), 1.0) as u64;
    let clock = v.pick(&[ready + near, ready + near, ready, ready - 1]);
    let restricted = v.pick(&[0, near / 4, near]);
    vector!(v, "exit_converts", [ready, ready + window, clock, restricted],
        {
            let mut capital = TrancheCapital {
                junior_reserve_shares: 9,
                junior_receipt_supply: 9,
                queued_receipts: 4,
                ..TrancheCapital::default()
            };
            let mut ticket = JuniorExitTicket {
                receipts: 4,
                ready_at: ready,
                expires_at: ready + window,
                ..JuniorExitTicket::default()
            };
            // The instruction caps the count the same way.
            ticket.convert(&mut capital, clock, restricted.min(clock.saturating_sub(ready)), false)?
        } => out => [out]);
}

/// Reserves, shares and a junior tranche. `prices` are the marks in the order that the caller reads them;
/// the first that isn't zero counts.
struct Funded {
    market: Market,
    unit: [u128; 2],
    reserves: [u64; 2],
    prices: [u128; 3],
    mark: u128,
}

fn funded(v: &mut Vectors) -> Funded {
    let mut market = Market {
        version: MARKET_LAYOUT_VERSION,
        ..Market::default()
    };
    let decimals = [0, 1].map(|_| v.pick(&[0_u8, 2, 6, 6, 9]));
    (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
    let unit = decimals.map(|decimals| market.normalize_amount(1, decimals).unwrap());
    let reserves = [0, 1].map(|_| v.small(45));
    let supply = 1_001 + v.small(50);
    for (side, atoms) in [
        (&mut market.base_side, reserves[0]),
        (&mut market.quote_side, reserves[1]),
    ] {
        side.reserves.live_reserve = atoms.into();
        side.shares.srlp_supply = supply;
    }
    let junior = (v.near(u128::from(supply) / 8, 2.0) as u64).min(supply - 1_000);
    market.tranches = TrancheCapital {
        junior_reserve_shares: junior,
        junior_receipt_supply: junior.max(1),
        ..TrancheCapital::default()
    };
    let (mark, near, other) = (v.int(80).max(1), v.near(1 << 60, 9.0), v.int(80));
    let prices = v.pick(&[[mark, near, other], [0, mark, other], [0, 0, mark]]);
    Funded {
        market,
        unit,
        reserves,
        prices,
        mark,
    }
}

/// A credit loss that has already left the reserves, taken from junior first.
fn loss(v: &mut Vectors) {
    let Funded {
        mut market,
        unit,
        reserves,
        prices,
        mark,
    } = funded(v);
    market.risk.base_price_ema_e18 = prices[0];
    market.amm.price_ema_e18 = prices[1];
    market.amm.launch_reference_price_e18 = prices[2];
    let supply = market.base_side.shares.srlp_supply;
    let base = mul_div_u128(u128::from(reserves[0]) * unit[0], mark, PRICE_SCALE).unwrap_or(0);
    let value = base.saturating_add(u128::from(reserves[1]) * unit[1]);
    let near = v.near(value / u128::from(supply), 1.0);
    let excess = v.pick(&[0, near, near]);
    market.tranches.overburned_loss_value = excess;
    let side = v.pick(&[0, 1]);
    let near = v.near(u128::from(reserves[side]) / 20 + 1, 3.0) as u64;
    let lost = v.pick(&[0, near, near, near]);
    let input = [
        mark,
        unit[0],
        unit[1],
        reserves[0].into(),
        reserves[1].into(),
        side as u128,
        lost.into(),
        supply.into(),
        market.tranches.junior_reserve_shares.into(),
        excess,
    ];
    v.line("credit_loss", &input, || {
        market.absorb_funded_credit_loss([MarketAsset::Base, MarketAsset::Quote][side], lost)?;
        let junior = market.tranches;
        Ok(vec![
            market.base_side.shares.srlp_supply.to_string(),
            junior.junior_reserve_shares.to_string(),
            junior.overburned_loss_value.to_string(),
        ])
    });
}

/// What the borrow rate reads: junior's cover of all debt, and how much of each token is lent.
fn rate_inputs(v: &mut Vectors) {
    let Funded {
        mut market,
        unit,
        reserves,
        prices,
        mark,
    } = funded(v);
    market.amm.price_ema_e18 = prices[0];
    market.risk.base_price_ema_e18 = prices[1];
    market.amm.launch_reference_price_e18 = prices[2];
    if v.pick(&[false, false, false, true]) {
        market.tranches = TrancheCapital {
            junior_receipt_supply: 9,
            ..TrancheCapital::default()
        };
    }
    let mut input = vec![
        mark,
        unit[0],
        unit[1],
        reserves[0].into(),
        reserves[1].into(),
        market.base_side.shares.srlp_supply.into(),
        market.tranches.junior_reserve_shares.into(),
    ];
    let mut owed = [[0_u128; 3]; 2];
    for (i, reserve) in reserves.into_iter().enumerate() {
        let index = u128::from(NAD) + v.small(33) as u128;
        for shares in &mut owed[i] {
            let near = v.near(u128::from(reserve) / 6, 4.0);
            *shares = v.pick(&[0, near, near]);
        }
        let cash = v.pick(&[0, reserve / 2, reserve]);
        input.extend(owed[i]);
        input.extend([index, cash.into()]);
        let asset = [MarketAsset::Base, MarketAsset::Quote][i];
        market.side_mut(asset).reserves.cash_reserve = cash;
        if i == 0 {
            market.debt.base_borrow_index_nad = index;
        } else {
            market.debt.quote_borrow_index_nad = index;
        }
    }
    (market.debt.fixed_base_shares, market.debt.fixed_quote_shares) = (owed[0][0], owed[1][0]);
    (market.debt.isolated_base_shares, market.debt.isolated_quote_shares) = (owed[0][1], owed[1][1]);
    (market.quote_hlp_vault.debt_shares, market.base_hlp_vault.debt_shares) = (owed[0][2], owed[1][2]);
    v.line("rate_inputs", &input, || {
        let read = |input: crate::math::borrow_controller::RiskRateInput| {
            [
                input.signal_nad.map_or("none".to_string(), |s| s.to_string()),
                input.utilization_bps.to_string(),
            ]
        };
        Ok(market.tranche_rate_inputs()?.into_iter().flat_map(read).collect())
    });
}
