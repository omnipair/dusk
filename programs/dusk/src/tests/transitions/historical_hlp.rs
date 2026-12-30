use super::*;
include!("../support/historical_hlp.rs");

mod paired_flash {
    include!("paired_flash.rs");
}

const EVEN: [u64; 2] = [250_000, 250_000];

fn replay(prefix: &str, spot_only: bool, depth: u64, pair: [u64; 2], trigger: u64, wait_s: Option<u64>) {
    let orders = orders(prefix, spot_only, depth);
    let [b, q] = pair;
    let wait = wait_s.map_or("none".to_string(), |v| v.to_string());
    let key = format!("{prefix},{spot_only},{depth},{b},{q},{trigger},{wait}");
    let mut path = Inventory::new(concentrated_config(), pair.map(|v| v * UNIT), None);
    let initial_scale = path.curve().scale;
    let mut since = None;
    let mut t = Metrics::default();
    let mut done = 0;
    let mut reason = "complete";
    for order in &orders {
        // No future mark and no buyer invented at the end of a sample.
        if let (Some(secs), Some(start)) = (wait_s, since) {
            if order.ms >= start + secs * 1000 {
                path.outside();
                t.buys += 1;
                since = None;
            }
        }
        let old = path.skew(0).signum();
        let mut next = path.clone();
        let mut log = t.clone();
        if let Err(why) = next.historical_order(*order, trigger, &mut log) {
            reason = why;
            break;
        }
        path = next;
        t = log;
        let sign = path.skew(0).signum();
        if sign == 0 {
            since = None;
        } else if old != sign || since.is_none() {
            since = Some(order.ms);
        }
        done += 1;
        assert!(path.curve().scale + 16 * ATOM >= initial_scale);
        path.realized(&mut t);
    }
    assert!(done > 0);
    let ([bp, qp], [bl, ql]) = path.realized(&mut t);
    let [bw, qw] = t.worst;
    let [bg, qg] = t.gross;
    let depth_gain = 100. * (t.unmatched / t.actual - 1.);
    let with_matching = 100. * (t.plain / t.actual - 1.);
    let mut probe = Metrics::default();
    let side = path.open_side();
    let order = Order {
        ms: 0,
        slot: SLOT,
        side,
        gross: 1_000 * UNIT,
    };
    path.clone().historical_order(order, trigger, &mut probe).unwrap();
    assert_eq!(probe.matched, 0);
    let next = 100. * (probe.plain / probe.actual - 1.);
    let [sr_base, sr_quote] = [0, 1].map(|i| ordinary_fees(&path, i));
    println!(
        concat!(
            "TAPE,{},{},{},{},{},{},{},{},{},{},{},{:.6},{:.6},",
            "{},{},{:.6},{:.6},{:.6},{:.6},{},{},{:.6},{},{}"
        ),
        key,
        orders.len(),
        done,
        reason,
        bg,
        qg,
        t.net,
        t.matched,
        t.returned,
        t.premium,
        t.buys,
        depth_gain,
        with_matching,
        bp,
        qp,
        bl,
        ql,
        bw,
        qw,
        t.max_order_diff,
        side,
        next,
        sr_base,
        sr_quote
    );
}

#[test]
fn recorded_market_flow() {
    for (prefix, count, spot) in [("GWrm", 148, 111), ("Bruf", 87, 41), ("HyDX", 1, 1)] {
        assert_eq!(orders(prefix, false, 1).len(), count);
        assert_eq!(orders(prefix, true, 1).len(), spot);
        for trigger in [10, 25, 50, 100, 200, 500, 0] {
            replay(prefix, false, 1, EVEN, trigger, None);
            if count == 1 {
                continue;
            }
            for wait in [0, 300, 3600] {
                replay(prefix, false, 1, EVEN, trigger, Some(wait));
            }
            replay(prefix, true, 1, EVEN, trigger, None);
            replay(prefix, false, 2, EVEN, trigger, None);
            for pair in [[499_500, 500], [500, 499_500]] {
                replay(prefix, false, 1, pair, trigger, None);
            }
        }
    }
}

#[test]
fn rescue_eligibility_on_a_two_vault_trade() {
    for i in 0..2 {
        let mut path = Inventory::new(concentrated_config(), EVEN.map(|v| v * UNIT), None);
        let quote = |p: &Inventory, j: usize| {
            p.market
                .price_hlp_flash_recovery(ASSETS[j], Default::default(), Default::default())
        };
        assert!(quote(&path, i).is_err());
        path.historical_order(
            Order {
                ms: 0,
                slot: SLOT,
                side: i,
                gross: CHUNK,
            },
            0,
            &mut Metrics::default(),
        )
        .unwrap();
        assert!(path.position[1 - i][i] > 0 && path.position[i][1 - i] < 0);
        path.market.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        let (offer, terms) = quote(&path, i).unwrap();
        assert!(!offer.full && offer.payment > 0);
        assert_eq!(
            quote(&path, 1 - i).unwrap_err(),
            crate::errors::ErrorCode::HlpNotLiquidatable.into()
        );
        let before = spot(&path.market);
        path.market.begin_hlp_flash_recovery(offer).unwrap();
        path.held[i] -= offer.collateral_debit;
        path.market.settle_hlp_flash_recovery(offer, terms, SLOT).unwrap();
        path.held[1 - i] += offer.reserve_credit;
        check(&path.market, path.held);
        let after = spot(&path.market);
        let ordinary = path.market.ordinary_inventory_point_nad().unwrap();
        assert!(before.abs_diff(after) <= 4);
        // The native mark assumes a completed hedge. It differs from the
        // price of the prototype's open, separately tracked inventory.
        assert!(before.abs_diff(path.curve().mark()) > PRICE_SCALE / 10_000);
        let book = [ordinary.base_reserve / ATOM, ordinary.quote_reserve / ATOM];
        assert!((book[i] - u128::from(path.ordinary[i])).abs_diff(path.position[1 - i][i] as u128) <= 4);
        println!("SCALE,{i},{},{}", path.curve().scale, book_scale(&path.market));
        println!(
            "SETTLED,{i},{before},{after},{},{},{},{},{},{}",
            path.ordinary[0],
            path.ordinary[1],
            ordinary.base_reserve / ATOM,
            ordinary.quote_reserve / ATOM,
            path.market.quote_hlp_withdrawal(Base, path.receipts[0]).unwrap(),
            path.market.quote_hlp_withdrawal(Quote, path.receipts[1]).unwrap()
        );
        println!(
            "OFFER,{i},{},{},{},{},{},{}",
            -path.position[i][1 - i],
            path.position[1 - i][i],
            offer.payment,
            offer.collateral_credit,
            offer.discount_bps,
            path.curve().mark()
        );
    }
}

#[test]
fn a_deposit_can_exceed_the_retired_quota_before_flow() {
    for target in ASSETS {
        let mut m = seeded(concentrated_config(), 0, 0);
        m.hlp_funding_limit.max_daily_bps = crate::state::DEFAULT_HLP_FUNDING_BPS;
        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        let limit = m.daily_limit_for_side(target.opposite(), crate::state::DEFAULT_HLP_FUNDING_BPS).unwrap();
        let amount = limit + UNIT;
        m.deposit_single_sided(target, amount, 1).unwrap();
        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        let counted = m.hlp_funding_at_ema(target, amount).unwrap();
        assert!(counted > limit);
        assert!(m.funding_vault(target.opposite()).debt_principal > 0);
        m.assert_market_invariants().unwrap();
        for a in ASSETS {
            assert_eq!(m.side(a).fees.swap_fee_custody_balance, 0);
        }
        println!("ADMISSION,{limit},{amount},{counted}");
    }
}
