use super::*;

impl Market {
    fn spot_pnl(&self, target: MarketAsset, price: u128) -> Result<i128> {
        let p = self.hlp_funding_limit.spot_position(target);
        let other = p.amount(target.opposite());
        let value = self.spot_convert(
            target.opposite(),
            other.unsigned_abs() as u64,
            price,
            if other < 0 { Rounding::Up } else { Rounding::Down },
        )?;
        Ok(p.amount(target) + other.signum() * i128::from(value))
    }
}

fn ready(config: AmmConfig, b: u64, q: u64) -> Market {
    let mut m = seeded(config, b, q);
    // Start with seasoned receipts and no intervening interest. The separate
    // maturity case exercises accrual across an actual deposit interval.
    m.hlp_funding_limit._reserved = [0; 6];
    m
}

fn fill(m: &mut Market, asset: MarketAsset, size: u64) -> AmmSwapQuote {
    let mut r = request(asset, size);
    r.current_slot = SLOT;
    let mut prepared = r.prepare(m).unwrap();
    let q = prepared.quote;
    let before_in = m.side(asset).reserves.cash_reserve;
    let before_out = m.side(asset.opposite()).reserves.cash_reserve;
    prepared
        .finalize_state(m, r.current_slot, 0, Default::default())
        .unwrap();
    m.assert_market_invariants().unwrap();
    assert_eq!(
        m.side(asset.opposite()).reserves.cash_reserve + q.amount_out,
        before_out
    );
    assert_eq!(
        m.side(asset).reserves.cash_reserve,
        before_in + q.fee.reserve_input_credit - q.fee.retained_surcharge
    );
    // A late curve refit can adjust the pre-settlement mark. The last
    // trade observation and executable price must agree after that step.
    assert!(spot(m).abs_diff(m.amm.last_trade_price_e18) < PRICE_SCALE / 100_000_000);
    q
}

#[test]
fn concentrated_orders_get_extra_room_only_while_small_and_inside_the_band() {
    for input in [Base, Quote] {
        let mut m = ready(concentrated_config(), 250_000 * UNIT, 250_000 * UNIT);
        m.config.swap_fee_bps = 4;
        // Half of four bp of each vault's equity at parity.
        let ordinary_cap = 50 * UNIT;
        let small = fill(&mut m.clone(), input, 2_000 * UNIT);
        let large = fill(&mut m.clone(), input, 25_000 * UNIT);
        let mut cpmm = ready(AmmConfig::default(), 250_000 * UNIT, 250_000 * UNIT);
        cpmm.config.swap_fee_bps = 4;
        let flat = fill(&mut cpmm, input, 2_000 * UNIT);
        for i in 0..2 {
            assert!(small.fee.spot_fills.input[i] > ordinary_cap);
            assert!(large.fee.spot_fills.input[i] <= ordinary_cap + 1);
            assert!(flat.fee.spot_fills.input[i] <= ordinary_cap + 1);
        }
        // Moving into the tail puts the input-side vault above its limit.
        // The other vault marks the same input lower and can still have room.
        fill(&mut m, input, 2_000 * UNIT);
        fill(&mut m, input, 200_000 * UNIT);
        assert_eq!(fill(&mut m, input, 2_000 * UNIT).fee.spot_fills.input[input.code() as usize], 0);
        assert!(fill(&mut m, input.opposite(), 2_000 * UNIT).fee.spot_fills.total_input() > 0);
    }
}

#[test]
fn repeated_small_orders_cannot_reopen_the_full_limit_on_each_fill() {
    for input in [Base, Quote] {
        let mut m = ready(concentrated_config(), 250_000 * UNIT, 250_000 * UNIT);
        m.config.swap_fee_bps = 4;
        let mut opened = 0_u64;
        for _ in 0..400 {
            let trade = fill(&mut m, input, 2_500 * UNIT);
            opened += trade.fee.spot_fills.input[input.code() as usize];
        }
        // Only the vault denominated in the input can be compared directly
        // with cumulative input. Bound both marked losses in their own asset.
        assert!(opened > 50 * UNIT && opened <= 300 * UNIT);
        for target in [Base, Quote] {
            assert!(m.spot_pnl(target, spot(&m)).unwrap() > -i128::from(800 * UNIT));
        }
        assert_eq!(fill(&mut m, input, 2_500 * UNIT).fee.spot_fills.input[input.code() as usize], 0);
        m.assert_market_invariants().unwrap();
    }
}

#[test]
fn real_depth_survives_settlement_and_opposing_orders_clear_inventory() {
    for config in [AmmConfig::default(), concentrated_config()] {
        for (b, q) in [(250_000, 250_000), (499_500, 500), (500_000, 0), (0, 500_000)] {
            for asset in [Base, Quote] {
                let mut m = ready(config, b * UNIT, q * UNIT);
                let mut plain = ready(config, 0, 0);
                let start = spot(&m);
                let before = book_scale(&m);
                let mut total = 0;
                for _ in 0..2 {
                    let mark = spot(&m);
                    let prior = m.clone();
                    let reference = request(asset, 25_000 * UNIT).prepare_ordinary_reference(&mut m.clone()).unwrap();
                    let trade = fill(&mut m, asset, 25_000 * UNIT);
                    assert!(trade.start_price_e18.abs_diff(mark) < PRICE_SCALE / 100_000_000);
                    fill(&mut plain, asset, 25_000 * UNIT);
                    assert!(start.abs_diff(spot(&m)) < start.abs_diff(spot(&plain)));
                    assert!(book_scale(&m) + 8 * u128::from(UNIT) >= before);
                    assert_eq!(trade.fee.maturity_debit, 0);
                    assert!(trade.amount_out >= reference.quote.amount_out);
                    for (i, target) in [Base, Quote].into_iter().enumerate() {
                        if [b, q][i] == 0 {
                            continue;
                        }
                        assert!(trade.fee.spot_fills.premium[i] > 0);
                        assert!(
                            m.spot_pnl(target, spot(&m)).unwrap() >= prior.spot_pnl(target, spot(&m)).unwrap() - 10,
                            "pnl={} target={target:?}",
                            m.spot_pnl(target, spot(&m)).unwrap()
                        );
                    }
                    total += trade.fee.spot_fills.input.iter().sum::<u64>();
                }
                assert!(total > 0);
                let prior = m.clone();
                let control = request(asset.opposite(), 40_000 * UNIT).prepare_ordinary_reference(&mut m.clone()).unwrap();
                let reverse = fill(&mut m, asset.opposite(), 40_000 * UNIT);
                assert!(reverse.amount_out > control.quote.amount_out);
                assert_eq!(reverse.fee.spot_fills.premium, [0, 0]);
                for target in [Base, Quote] {
                    let p = m.hlp_funding_limit.spot_position(target);
                    assert_eq!(p.amount(target.opposite()), 0);
                    // Closing at the current mark realizes the prior inventory's P&L.
                    assert!(p.amount(target) >= prior.spot_pnl(target, spot(&prior)).unwrap() - 10);
                }
                assert!(book_scale(&m) + 24 * u128::from(UNIT) >= before);
            }
        }
    }
}

#[test]
fn paired_purchase_retires_both_positions_without_trading_ordinary_reserves() {
    for (b, q) in [(250_000, 250_000), (499_500, 500), (500_000, 0), (0, 500_000)] {
        for asset in [Base, Quote] {
            let mut m = ready(concentrated_config(), b * UNIT, q * UNIT);
            fill(&mut m, asset, 35_000 * UNIT);
            let mark = spot(&m);
            m.risk.base_price_ema_e18 = mark;
            m.risk.quote_price_ema_e18 = PRICE_SCALE * PRICE_SCALE / mark;
            let before = m.ordinary_inventory_point_nad().unwrap();
            let cash = [
                m.side(asset).reserves.cash_reserve,
                m.side(asset.opposite()).reserves.cash_reserve,
            ];
            let (quote, resumed) = m
                .price_hlp_flash_recovery(asset, Default::default(), Default::default())
                .unwrap();
            assert!(!quote.full && resumed == 0);
            assert!(quote.payment > 0 && quote.collateral_credit > 0 && (1..=50).contains(&quote.discount_bps));
            let pre = m.clone();
            m.begin_hlp_flash_recovery(quote).unwrap();
            assert!(m
                .price_hlp_flash_recovery(asset, Default::default(), Default::default())
                .is_err());
            m.settle_hlp_flash_recovery(quote, resumed, SLOT).unwrap();
            assert!(!m.hlp_flash_open());
            assert_eq!(cash[0] - quote.collateral_debit, m.side(asset).reserves.cash_reserve);
            assert_eq!(cash[1] + quote.payment, m.side(asset.opposite()).reserves.cash_reserve);
            assert_eq!(before, m.ordinary_inventory_point_nad().unwrap());
            assert_eq!(spot(&m), mark);
            for t in [Base, Quote] {
                let p = m.hlp_funding_limit.spot_position(t);
                assert_eq!(p.amount(t.opposite()), 0);
                let prior = pre.hlp_funding_limit.spot_position(t);
                let other = prior.amount(t.opposite()).unsigned_abs();
                let fair = pre.spot_convert(t.opposite(), other as u64, mark,
                    if t == asset { Rounding::Down } else { Rounding::Up }).unwrap();
                // Charge only this vault's own share of the reward. Removing
                // it recovers the previous no-loss check at the trade mark.
                let factor = u128::from(10_000 - quote.discount_bps);
                let (delta, cost) = if t == asset {
                    let debit = u128::from(fair) * 10_000 / factor;
                    (-(debit as i128), debit - u128::from(fair))
                } else {
                    let credit = (u128::from(fair) * factor).div_ceil(10_000);
                    (credit as i128, u128::from(fair) - credit)
                };
                assert_eq!(p.amount(t), prior.amount(t) + delta);
                assert!(p.amount(t) + cost as i128 >= -8, "{t:?} {p:?}");
            }
        }
    }
}

#[test]
fn active_rescue_discount_is_linear_and_capped() {
    // At parity this single vault owns 250k. Seed only the signed customer
    // leg to hold both the price and the allowance constant.
    for (lambda, limit) in [(0, 12_u128), (2_500, 150_u128)] {
        let mut market = ready(concentrated_config(), 250_000 * UNIT, 0);
        if lambda > 0 {
            bind_test_oracle(&mut market, lambda, PRICE_SCALE);
        }
        let risk = market.current_risk_at_slot(market.amm.last_observation_slot).unwrap();
        let price = spot(&market).min(risk.base_price_ema_e18);
        let owned = share(market.curve_reserve(Base).unwrap(), market.base_hlp_vault.srlp_shares,
            market.base_side.shares.srlp_supply);
        let capital = market.spot_convert(Base, owned, price, Rounding::Up).unwrap();
        for (percent, expected) in [(1, 0), (50, 25), (80, 40), (100, 50), (150, 50)] {
            let mut m = market.clone();
            // First whole atom at or above the requested utilization.
            let size = (u128::from(capital) * limit * percent).div_ceil(1_000_000) as u64;
            let mut fills = crate::transitions::amm::SpotFills::default();
            fills.input[0] = size;
            fills.output[0] = size;
            m.record_spot_fills(Quote, fills).unwrap();
            m.apply_spot_cash(Quote, i128::from(size)).unwrap();
            m.apply_spot_cash(Base, -i128::from(size)).unwrap();
            m.assert_market_invariants().unwrap();
            let (quote, resumed) = m.price_hlp_flash_recovery(Quote, Default::default(), Default::default()).unwrap();
            assert_eq!(resumed, 0);
            assert_eq!(quote.discount_bps, expected, "weight {lambda}, used {percent}%");
            assert_eq!(quote.collateral_debit, size);
            let payment = m.spot_convert(Quote, size, price, Rounding::Up).unwrap();
            assert_eq!(quote.reserve_credit, payment - payment * u64::from(expected) / 10_000);
        }
    }
}

#[test]
fn paired_discount_tracks_used_room_and_reverse_swaps_reopen_it() {
    for asset in [Base, Quote] {
        for lambda in [0, 2_500] {
            let mut m = ready(concentrated_config(), 250_000 * UNIT, 250_000 * UNIT);
            if lambda > 0 {
                bind_test_oracle(&mut m, lambda, PRICE_SCALE);
            }
            let quote = |market: &Market| {
                let (q, resume) = market
                    .price_hlp_flash_recovery(asset, Default::default(), Default::default())
                    .unwrap();
                assert!(!q.full && resume == 0);
                q
            };
            let next = |market: &Market| {
                fill(&mut market.clone(), asset, 2_000 * UNIT).fee.spot_fills.total_input()
            };
            let mut last = 0;
            let mut previous = u64::MAX;
            for _ in 0..8 {
                let trade = fill(&mut m, asset, 2_000 * UNIT);
                let opened = trade.fee.spot_fills.total_input();
                assert!(opened > 0 && opened < previous);
                previous = opened;
                let q = quote(&m);
                assert!((last..=50).contains(&q.discount_bps));
                last = q.discount_bps;
                // The reward is bounded at both marks, including atom rounding.
                for price in [spot(&m), m.risk.base_price_ema_e18] {
                    let fair = m.spot_convert(asset.opposite(), q.reserve_credit, price, Rounding::Up).unwrap();
                    assert!(u128::from(fair) * 10_000 >= u128::from(q.collateral_debit) * u128::from(10_000 - q.discount_bps));
                }
            }
            assert!(last >= 25);
            let scarce = next(&m);
            let mut no_fee = m.clone();
            no_fee.config.swap_fee_bps = 0;
            assert_eq!(quote(&no_fee).discount_bps, 0);

            // Only reverse flow has arrived so far. A keeper later pays for the rest.
            let reverse = quote(&m).payment / 2;
            fill(&mut m, asset.opposite(), reverse);
            let partially_restored = next(&m);
            let q = quote(&m);
            assert!(q.discount_bps > 0 && q.discount_bps < last);
            assert!(partially_restored > scarce);
            let mark = spot(&m);
            let before = m.ordinary_inventory_point_nad().unwrap();
            m.begin_hlp_flash_recovery(q).unwrap();
            m.settle_hlp_flash_recovery(q, 0, SLOT).unwrap();
            assert_eq!(spot(&m), mark);
            assert_eq!(m.ordinary_inventory_point_nad().unwrap(), before);
            assert!(next(&m) > partially_restored);
            for t in [Base, Quote] {
                assert_eq!(m.hlp_funding_limit.spot_position(t).amount(t.opposite()), 0);
            }
        }
    }
}


#[test]
fn a_same_market_rescue_needs_real_payment_and_exits_can_precede_it() {
    let mut start = ready(concentrated_config(), 250_000 * UNIT, 250_000 * UNIT);
    for _ in 0..8 {
        fill(&mut start, Quote, 2_000 * UNIT);
    }

    // Without a keeper the two owners can exit in either order. Each takes
    // its own signed leg. Quote hLP must supply the base it owes.
    for first in [Base, Quote] {
        let mut m = start.clone();
        m.settle_hlp_funding().unwrap();
        for owner in [first, first.opposite()] {
            let due = m.hlp_funding_limit.spot_position(owner).amount(owner.opposite());
            let supply = m.funding_vault(owner.opposite()).hlp_supply;
            let exit = m.withdraw_single_sided(owner, supply).unwrap();
            assert!(exit.target_amount_out > 0);
            assert_eq!(exit.opposite_amount_out, due);
            assert_eq!(due > 0, owner == Base);
            m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
            m.assert_market_invariants().unwrap();
        }
    }

    // Isolate EMA lag with the same book and order sizes. The session
    // payment is fixed at begin. Swapping its collateral does move spot.
    for aligned in [false, true] {
        let mut m = start.clone();
        let before = spot(&m);
        if aligned {
            m.risk.base_price_ema_e18 = before;
            m.risk.quote_price_ema_e18 = PRICE_SCALE * PRICE_SCALE / before;
        }
        let (q, resume) = m.price_hlp_flash_recovery(Quote, Default::default(), Default::default()).unwrap();
        assert!(!q.full && resume == 0);
        m.begin_hlp_flash_recovery(q).unwrap();
        let swap = fill(&mut m, Quote, q.collateral_credit);
        assert_eq!(swap.fee.spot_fills.total_input(), 0);
        let after_swap = spot(&m);
        assert!(after_swap > before);
        if !aligned {
            // A keeper with only the proceeds cannot fund this transaction.
            // Discard this clone without crediting a payment.
            assert!(swap.amount_out < q.payment);
            continue;
        }
        assert!(swap.amount_out >= q.payment);
        let book = m.ordinary_inventory_point_nad().unwrap();
        m.settle_hlp_flash_recovery(q, resume, SLOT).unwrap();
        assert_eq!(spot(&m), after_swap);
        assert_eq!(m.ordinary_inventory_point_nad().unwrap(), book);
        for owner in [Base, Quote] {
            assert_eq!(m.hlp_funding_limit.spot_position(owner).amount(owner.opposite()), 0);
        }
    }
}

#[test]
fn partial_and_last_exits_own_their_opposite_tokens_in_either_order() {
    for (b, q) in [(250_000, 250_000), (499_500, 500)] {
        for input in [Base, Quote] {
            let mut origin = ready(concentrated_config(), b * UNIT, q * UNIT);
            fill(&mut origin, input, 35_000 * UNIT);
            let mark = spot(&origin);
            let mut results = Vec::new();
            for first in [Base, Quote] {
                let mut m = origin.clone();
                let mut payouts = [0i128; 2];
                for target in [first, first.opposite()] {
                    let held = m.hlp_funding_limit.spot_position(target);
                    let supply = m.funding_vault(target.opposite()).hlp_supply;
                    let mut net = 0i128;
                    for amount in [supply / 3, supply - supply / 3] {
                        let own = m.side(target).reserves.cash_reserve;
                        let other = m.side(target.opposite()).reserves.cash_reserve;
                        let exit = m.withdraw_single_sided(target, amount).unwrap();
                        assert_eq!(own - exit.target_amount_out, m.side(target).reserves.cash_reserve);
                        assert_eq!(
                            i128::from(other) - exit.opposite_amount_out,
                            i128::from(m.side(target.opposite()).reserves.cash_reserve)
                        );
                        assert_eq!(exit.opposite_amount_out < 0, target == input);
                        net += exit.opposite_amount_out;
                        payouts[target.code() as usize] += i128::from(exit.target_amount_out);
                        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                        assert!(spot(&m).abs_diff(mark) < PRICE_SCALE / 100_000_000);
                        m.assert_market_invariants().unwrap();
                    }
                    assert_eq!(net, held.amount(target.opposite()));
                    assert_eq!(m.hlp_funding_limit.spot_position(target), Default::default());
                }
                results.push(payouts);
            }
            for i in 0..2 {
                assert!(results[0][i].abs_diff(results[1][i]) <= 8);
            }
        }
    }
}

fn share(x: u64, n: u64, d: u64) -> u64 {
    u64::try_from(u128::from(x) * u128::from(n) / u128::from(d)).unwrap()
}

include!("../support/spot_orders.rs");

/// Signed marked exit value after all explicitly paid inventory charges.
/// Counterfactual replay with a fixed market clock isolates trading. No
/// independent reference fills, public loans or funding periods are inferred.
fn replay(label: &str, flow: &[Order], b: u64, q: u64, interval: usize) {
    let mut m = ready(concentrated_config(), b * UNIT, q * UNIT);
    let before = book_scale(&m);
    let mut plain_move = 0f64;
    let mut actual_move = 0f64;
    let mut customer_value = 0f64;
    let mut ordinary_value = 0f64;
    let mut turnover = 0f64;
    let mut vault = 0f64;
    let mut rescue = 0;
    let mut paid = 0f64;
    let mut last = 0;
    let mut worst = [0.0f64; 2];
    let mut adverse = [0i128; 2];
    for (index, &order) in flow.iter().enumerate() {
        assert!(order.ms > last);
        last = order.ms;
        let input = [Base, Quote][order.side];
        let point = m.ordinary_curve_point_nad().unwrap();
        let geometry = m.current_concentrated_curve_geometry().unwrap().unwrap();
        let prior = m.clone();
        let trade = fill(&mut m, input, order.gross);
        for (i, target) in [Base, Quote].into_iter().enumerate() {
            let old = prior.spot_pnl(target, spot(&prior)).unwrap();
            let moved = prior.spot_pnl(target, spot(&m)).unwrap();
            adverse[i] += (old - moved).max(0);
        }
        let total = trade.fee.reserve_input_credit - trade.fee.retained_surcharge;
        let direct = trade.fee.spot_fills.input.iter().sum::<u64>();
        let scale = if input == Base {
            trade.start_price_e18 as f64 / PRICE_SCALE as f64
        } else {
            1.
        };
        let premium = trade.fee.spot_fills.premium.iter().sum::<u64>();
        assert_eq!(total, trade.fee.amount_in_for_quote + premium);
        assert_eq!(
            trade.fee.total_fee_debit,
            premium + trade.fee.retained_surcharge + trade.fee.claimable_fee_debit
        );
        // Give the ordinary-only counterfactual the same starting point,
        // common fees and full order. Compare actual executable marks,
        // including the refit, independent of the split between books.
        let direction = if input == Base {
            ConcentratedCurveDirection::BaseToQuote
        } else {
            ConcentratedCurveDirection::QuoteToBase
        };
        let plain = geometry
            .quote_exact_in_prevalidated(point, m.normalize_amount(total.into(), 6).unwrap(), direction)
            .unwrap();
        let out = m.denormalize_amount_floor(plain.amount_out, 6).unwrap();
        assert!(trade.amount_out >= out, "{label} at {index}");
        let price = geometry.spot_price_e18_prevalidated(plain.end).unwrap();
        let relative = |p: u128| (p as f64 / trade.start_price_e18 as f64).ln().abs();
        plain_move += relative(price);
        actual_move += relative(spot(&m));
        let price_out = if input == Quote {
            trade.start_price_e18 as f64 / PRICE_SCALE as f64
        } else {
            1.
        };
        customer_value += trade.amount_out as f64 * price_out;
        ordinary_value += out as f64 * price_out;
        turnover += order.gross as f64 * scale;
        vault += direct as f64 * scale;
        paid += premium as f64 * scale;
        if interval > 0 && (index + 1) % interval == 0 {
            for target in [input, input.opposite()] {
                let other = target.opposite();
                if m.hlp_funding_limit.spot_position(target).amount(other) >= 0
                    && m.hlp_funding_limit.spot_position(other).amount(target) <= 0
                {
                    continue;
                }
                // Hypothetical immediate buyers at an independent price equal
                // to the ending mark. No stale-EMA gain in this comparison.
                let mark = spot(&m);
                let orig = m.risk;
                m.risk.base_price_ema_e18 = mark;
                m.risk.quote_price_ema_e18 = PRICE_SCALE * PRICE_SCALE / mark;
                let (quote, resume) = m
                    .price_hlp_flash_recovery(target, Default::default(), Default::default())
                    .unwrap();
                m.begin_hlp_flash_recovery(quote).unwrap();
                m.settle_hlp_flash_recovery(quote, resume, SLOT).unwrap();
                m.risk = orig;
                assert_eq!(spot(&m), mark);
                rescue += 1;
            }
        }
        for (i, t) in [Base, Quote].into_iter().enumerate() {
            worst[i] = worst[i].min(m.spot_pnl(t, spot(&m)).unwrap() as f64 / ([b, q][i] * UNIT) as f64 * 100.);
        }
        assert!(
            book_scale(&m) + 32 * u128::from(UNIT) * flow.len() as u128 >= before,
            "srLP at {}: {} -> {}",
            order.slot,
            before,
            book_scale(&m)
        );
    }
    let mark = spot(&m);
    let mut principal = [0.; 2];
    let mut net = [0.; 2];
    for (i, target) in [Base, Quote].into_iter().enumerate() {
        let vault = m.funding_vault(target.opposite());
        let amount = vault.hlp_supply;
        let fees = |index: u128, unallocated: u64| {
            u64::try_from(mul_div_u128(index, amount.into(), 1u128 << 64).unwrap()).unwrap() + unallocated
        };
        let base_fee = fees(
            vault.base_swap_fee_growth_index_q64,
            vault.unallocated_base_swap_fee_amount,
        );
        let quote_fee = fees(
            vault.quote_swap_fee_growth_index_q64,
            vault.unallocated_quote_swap_fee_amount,
        );
        let income = if target == Base {
            base_fee + m.spot_convert(Quote, quote_fee, mark, Rounding::Down).unwrap()
        } else {
            quote_fee + m.spot_convert(Base, base_fee, mark, Rounding::Down).unwrap()
        };
        let exit = m.withdraw_single_sided(target, amount).unwrap();
        println!(
            "EXIT fixed {label} {b} {q} {interval} {i} {mark} {} {} {base_fee} {quote_fee}",
            exit.target_amount_out, exit.opposite_amount_out
        );
        let opposite = m
            .spot_convert(
                target.opposite(),
                exit.opposite_amount_out.unsigned_abs() as u64,
                mark,
                Rounding::Down,
            )
            .unwrap();
        let value = i128::from(exit.target_amount_out) + exit.opposite_amount_out.signum() * i128::from(opposite);
        let benchmark = ([b, q][i] * UNIT) as f64;
        principal[i] = 100. * (value as f64 / benchmark - 1.);
        net[i] = principal[i] + 100. * income as f64 / benchmark;
        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        m.assert_market_invariants().unwrap();
    }
    assert!(
        paid > 0. && actual_move < plain_move,
        "{label} {actual_move} >= {plain_move}"
    );
    // Mark losses on already-open inventory stay with its owner. Keep the
    // one-bp bound on all other principal drift, and check actual returns
    // including the same vault's earned fees even with no keeper.
    for i in 0..2 {
        let risk = 100. * adverse[i] as f64 / ([b, q][i] * UNIT) as f64;
        assert!(principal[i] + risk > -0.01, "{label} {principal:?} {risk}");
        assert!(net[i] >= 0., "{label} {net:?}");
    }
    println!(
        "FLOW {label} {} {b} {interval} {rescue} {:.3} {:.3} {:.3} {:.3} {:.5} {:.5} {:.5} {:.5} {:.5} {:.5}",
        flow.len(),
        100. * vault / turnover,
        100. * (1. - actual_move / plain_move),
        10000. * paid / turnover,
        10000. * (customer_value / ordinary_value - 1.),
        principal[0],
        principal[1],
        net[0],
        net[1],
        worst[0],
        worst[1]
    );
}

#[test]
fn trading_replay() {
    let one_way: Vec<_> = (1..=40)
        .map(|i| Order {
            slot: i,
            ms: i,
            side: 0,
            gross: 25_000 * UNIT,
        })
        .collect();
    let buy: Vec<_> = one_way.iter().map(|o| Order { side: 1, ..*o }).collect();
    let chop: Vec<_> = one_way
        .iter()
        .map(|o| Order {
            side: o.ms as usize % 2,
            ..*o
        })
        .collect();
    for (b, q) in [(250_000, 250_000), (499_500, 500)] {
        for keeper in [0, 10, 1] {
            for (label, orders) in [
                ("sell", &one_way),
                ("buy", &buy),
                ("spotGWrm", &orders("GWrm", true, 1)),
                ("spotBruf", &orders("Bruf", true, 1)),
                ("chop", &chop),
                ("GWrm", &orders("GWrm", false, 1)),
                ("Bruf", &orders("Bruf", false, 1)),
                ("HyDX", &orders("HyDX", false, 1)),
            ] {
                if !orders.is_empty() {
                    replay(label, orders, b, q, keeper);
                }
            }
        }
    }
}

#[test]
fn guided_inventory_tapers_with_the_smaller_pricing_weight() {
    for (lambda, bps) in [(1, 4), (1_250, 75), (2_500, 150), (5_000, 150), (7_500, 150), (8_750, 75)] {
        let mut m = ready(AmmConfig::default(), 250_000 * UNIT, 0);
        bind_test_oracle(&mut m, lambda, PRICE_SCALE);
        let q = fill(&mut m, Quote, 25_000 * UNIT);
        let expected = 250_000 * UNIT * bps / 20_000;
        assert!(q.fee.spot_fills.input[0].abs_diff(expected) <= 1, "lambda={lambda}");
        assert_eq!(q.fee.spot_fills.input[1], 0);
    }
}

#[test]
fn guided_openings_use_vault_equity_and_retain_the_ordinary_quote() {
    for config in [AmmConfig::default(), concentrated_config()] {
        for input in [Base, Quote] {
            let mut m = ready(config, 250_000 * UNIT, 125_000 * UNIT);
            bind_test_oracle(&mut m, 2_500, PRICE_SCALE);
            m.config.swap_fee_bps = 1;
            let size = 25_000 * UNIT;
            let ordinary = request(input, size).prepare_ordinary_reference(&mut m.clone()).unwrap();
            let first = fill(&mut m, input, size);
            assert!(first.amount_out >= ordinary.quote.amount_out);
            assert_eq!(first.fee.claimable_fee_debit, ordinary.quote.fee.claimable_fee_debit);
            // At parity each vault can use half of its own 150 bp budget.
            for (i, equity) in [250_000 * UNIT, 125_000 * UNIT].into_iter().enumerate() {
                let expected = equity * 150 / 20_000;
                assert!(first.fee.spot_fills.input[i].abs_diff(expected) <= 1);
            }
            let next = fill(&mut m, input, size);
            for i in 0..2 {
                assert!(next.fee.spot_fills.input[i] < first.fee.spot_fills.input[i]);
            }
            m.config.swap_fee_bps = 0;
            assert_eq!(fill(&mut m, input, size).fee.spot_fills.total_input(), 0);
            assert!(fill(&mut m, input.opposite(), size).fee.spot_fills.total_input() > 0);
            for target in [Base, Quote] {
                assert_eq!(m.hlp_funding_limit.spot_position(target).amount(target.opposite()), 0);
            }
        }
    }
}

#[test]
fn oracle_and_native_depth_preserve_the_ordinary_quote_in_both_directions() {
    for config in [AmmConfig::default(), concentrated_config()] {
        for lambda in [0, 2_500, 9_999] {
            for asset in [Base, Quote] {
                let mut m = ready(config, 250_000 * UNIT, 250_000 * UNIT);
                bind_test_oracle(&mut m, lambda, 3 * PRICE_SCALE / 2);
                let initial = 1_000 * UNIT;
                let mut amount = initial;
                let mut active = false;
                for side in [asset, asset.opposite()] {
                    let r = request(side, amount);
                    let reference = r.prepare_ordinary_reference(&mut m.clone()).unwrap();
                    let mut swap = r.prepare(&mut m).unwrap();
                    assert!(swap.quote.amount_out >= reference.quote.amount_out);
                    assert_eq!(swap.quote.fee.claimable_fee_debit, reference.quote.fee.claimable_fee_debit);
                    active |= swap.quote.fee.spot_fills.total_input() > 0;
                    amount = swap.quote.amount_out;
                    swap.finalize_state(&mut m, SLOT, 0, Default::default()).unwrap();
                    m.assert_market_invariants().unwrap();
                }
                assert!(active && amount <= initial, "lambda={lambda} {asset:?} active={active} out={amount}");
            }
        }
    }
}

#[test]
fn zero_fee_markets_can_close_but_never_open_spot_exposure() {
    let mut m = ready(concentrated_config(), 250_000 * UNIT, 250_000 * UNIT);
    let first = fill(&mut m, Base, 25_000 * UNIT);
    assert!(first.fee.spot_fills.total_input() > 0);
    m.config.swap_fee_bps = 0;
    let next = fill(&mut m, Base, 25_000 * UNIT);
    assert_eq!(next.fee.spot_fills.total_input(), 0);
    let reverse = fill(&mut m, Quote, 25_000 * UNIT);
    assert!(reverse.fee.spot_fills.total_input() > 0);
    for target in [Base, Quote] {
        assert_eq!(m.hlp_funding_limit.spot_position(target).amount(target.opposite()), 0);
    }
}

#[test]
fn ordinary_holders_keep_the_exact_same_inventory_after_an_equivalent_funded_leg() {
    // Force actual interest, retain the usual settlement rounding, and
    // give the control identical hLPs. Only customer fills are different.
    for (b, q) in [(250_000, 250_000), (499_500, 500), (500, 499_500)] {
        for input in [Base, Quote] {
            let mut m = ready(concentrated_config(), b * UNIT, q * UNIT);
            for step in 1..=4 {
                let mut control = m.clone();
                let mut order = request(input, 25_000 * UNIT);
                order.current_slot = SLOT + step * 1500;
                let mut live = order.prepare(&mut m).unwrap();
                let dx = live.quote.fee.spot_fills.total_input();
                assert!(dx > 0);
                // Match the exact funded leg. The live order has already
                // paid its entire base fee, including on the hLP input.
                let fees = live.quote.fee;
                let net = fees.reserve_input_credit - fees.retained_surcharge - dx;
                control.config.swap_fee_bps = 0;
                order.reserve_credit = net;
                let probe = order.prepare_ordinary_reference(&mut control.clone()).unwrap();
                order.reserve_credit += probe.quote.settlement_rounding.total();
                let mut plain = order.prepare_ordinary_reference(&mut control).unwrap();
                control.config.swap_fee_bps = m.config.swap_fee_bps;
                // Give both books the identical LP fee and depth-refill budget.
                plain.quote.fee.reserve_credit += fees.base_fee_debit;
                plain.quote.fee.base_fee_debit = fees.base_fee_debit;
                plain.quote.fee.claimable_fee_debit = fees.claimable_fee_debit;
                plain.quote.fee.total_fee_debit = fees.claimable_fee_debit;
                assert_eq!(
                    plain.quote.fee.amount_in_for_quote,
                    fees.reserve_input_credit - fees.retained_surcharge - dx
                );
                assert_eq!(
                    plain.quote.gross_amount_out,
                    live.quote.gross_amount_out - fees.spot_fills.total_output().unwrap()
                );
                for (market, swap) in [(&mut m, &mut live), (&mut control, &mut plain)] {
                    swap.finalize_state(market, order.current_slot, 0, Default::default())
                        .unwrap();
                    market.assert_market_invariants().unwrap();
                }
                assert_eq!(
                    m.ordinary_inventory_point_nad().unwrap(),
                    control.ordinary_inventory_point_nad().unwrap()
                );
                assert_eq!(spot(&m), spot(&control));
                for t in [Base, Quote] {
                    assert_eq!(m.hlp_funding_debt(t).unwrap(), control.hlp_funding_debt(t).unwrap());
                }
                let burn = RESERVE / 10;
                let a = m.clone().remove_liquidity(burn).unwrap();
                let c = control.remove_liquidity(burn).unwrap();
                assert_eq!(
                    (a.base_amount_out, a.quote_amount_out),
                    (c.base_amount_out, c.quote_amount_out)
                );
            }
        }
    }
}

/// Keep actual slot gaps between spot orders. Let the protocol advance
/// interest and risk normally. Only buy when the offer can clear against
/// the live mark, without resetting the EMA or assuming another venue.
#[test]
fn timed_spot_orders_with_indexed_funding() {
    for label in ["GWrm", "Bruf", "HyDX"] {
        let orders = orders(label, true, 1);
        for (b, q) in [(250_000, 250_000), (499_500, 500), (500, 499_500)] {
            for external in [false, true] {
                let mut m = ready(concentrated_config(), b * UNIT, q * UNIT);
                let mut clears = 0;
                let mut last = SLOT;
                let mut fees = 0f64;
                let mut flow = 0f64;
                let mut funding = [0u128; 2];
                let mut marked_cost = [0u128; 2];
                let mut ordinary_output = 0f64;
                let mut delivered = 0f64;
                let mut actual = 0f64;
                let mut ordinary = 0f64;
                for order in &orders {
                    let input = [Base, Quote][order.side];
                    let mut req = request(input, order.gross);
                    last = SLOT + order.slot - orders[0].slot;
                    req.current_slot = last;
                    req.current_unix_timestamp = (order.ms / 1000) as i64;
                    let mut control = m.clone();
                    let mut p = req.prepare(&mut m).unwrap();
                    let mut c = req.prepare_ordinary_reference(&mut control).unwrap();
                    assert_eq!(p.quote.start_price_e18, c.quote.start_price_e18);
                    assert!(p.quote.amount_out >= c.quote.amount_out, "{label} at {last}");
                    let scale = if input == Base {
                        p.quote.start_price_e18 as f64 / PRICE_SCALE as f64
                    } else {
                        1.
                    };
                    flow += scale * order.gross as f64;
                    let output_price = if input == Quote {
                        p.quote.start_price_e18 as f64 / PRICE_SCALE as f64
                    } else {
                        1.
                    };
                    delivered += p.quote.amount_out as f64 * output_price;
                    ordinary_output += c.quote.amount_out as f64 * output_price;
                    fees += scale * p.quote.fee.spot_fills.premium.iter().sum::<u64>() as f64;
                    let receipt = p.finalize_state(&mut m, last, 0, Default::default()).unwrap();
                    c.finalize_state(&mut control, last, 0, Default::default()).unwrap();
                    let distance = |book: &Market| (spot(book) as f64 / p.quote.start_price_e18 as f64).ln().abs();
                    actual += distance(&m);
                    ordinary += distance(&control);
                    funding[0] += u128::from(receipt.base_rebalance.interest_paid);
                    funding[1] += u128::from(receipt.quote_rebalance.interest_paid);
                    for (i, leg) in [receipt.base_rebalance, receipt.quote_rebalance]
                        .into_iter()
                        .enumerate()
                    {
                        marked_cost[i] += u128::from(
                            m.spot_convert(
                                [Quote, Base][i],
                                leg.interest_paid,
                                p.quote.start_price_e18,
                                Rounding::Up,
                            )
                            .unwrap(),
                        );
                    }
                    m.assert_market_invariants().unwrap();
                    if external {
                        for target in [Base, Quote] {
                            let mark = spot(&m);
                            let Ok((offer, 0)) =
                                m.price_hlp_flash_recovery(target, Default::default(), Default::default())
                            else {
                                continue;
                            };
                            if offer.full
                                || m.spot_convert(target, offer.collateral_credit, mark, Rounding::Down)
                                    .unwrap()
                                    < offer.payment
                            {
                                continue;
                            }
                            m.begin_hlp_flash_recovery(offer).unwrap();
                            m.settle_hlp_flash_recovery(offer, 0, last).unwrap();
                            assert_eq!(spot(&m), mark);
                            clears += 1;
                        }
                    }
                }
                m.settle_hlp_funding().unwrap();
                let mark = spot(&m);
                let mut principal = [0.; 2];
                let mut yield_pct = [0.; 2];
                let mut net = [0.; 2];
                for (i, target) in [Base, Quote].into_iter().enumerate() {
                    let vault = m.funding_vault(target.opposite());
                    let supply = vault.hlp_supply;
                    let index = |x: u128| mul_div_u128(x, supply.into(), 1u128 << 64).unwrap() as u64;
                    let base = index(vault.base_swap_fee_growth_index_q64)
                        + vault.unallocated_base_swap_fee_amount
                        + index(vault.base_interest_growth_index_q64)
                        + vault.unallocated_base_interest_amount;
                    let quote = index(vault.quote_swap_fee_growth_index_q64)
                        + vault.unallocated_quote_swap_fee_amount
                        + index(vault.quote_interest_growth_index_q64)
                        + vault.unallocated_quote_interest_amount;
                    let earned = if target == Base {
                        base + m.spot_convert(Quote, quote, mark, Rounding::Down).unwrap()
                    } else {
                        quote + m.spot_convert(Base, base, mark, Rounding::Down).unwrap()
                    };
                    let exit = m.withdraw_single_sided(target, supply).unwrap();
                    let other = exit.opposite_amount_out;
                    println!(
                        "EXIT timed {label} {b} {q} {} {i} {mark} {} {other} {base} {quote}",
                        u8::from(external), exit.target_amount_out
                    );
                    let amount = m
                        .spot_convert(
                            target.opposite(),
                            other.unsigned_abs() as u64,
                            mark,
                            if other < 0 { Rounding::Up } else { Rounding::Down },
                        )
                        .unwrap();
                    let value = i128::from(exit.target_amount_out) + other.signum() * i128::from(amount);
                    let benchmark = ([b, q][i] * UNIT) as f64;
                    principal[i] = 100. * (value as f64 / benchmark - 1.);
                    yield_pct[i] = 100. * earned as f64 / benchmark;
                    net[i] = principal[i] + yield_pct[i];
                    m.finalize_amm_transition_and_observe_risk(last).unwrap();
                    m.assert_market_invariants().unwrap();
                }
                assert!(actual < ordinary);
                println!("TIMED {label} {} {b} {q} {} {clears} {:.3} {:.3} {:.5} {:.5} {:.5} {:.5} {:.5} {:.5} {} {} {:.5} {:.5} {:.3}",
                 orders.len(),u8::from(external),100.*(1.-actual/ordinary),10000.*fees/flow,principal[0],principal[1],yield_pct[0],yield_pct[1],net[0],net[1],funding[0],funding[1],
                 100.*marked_cost[0] as f64/(b*UNIT) as f64,100.*marked_cost[1] as f64/(q*UNIT) as f64,
                 10000.*(delivered/ordinary_output-1.));
            }
        }
    }
}

#[test]
fn terminal_close_consumes_only_the_frozen_vaults_spot_inventory() {
    for input in [Base, Quote] {
        let mut m = ready(concentrated_config(), 20_000 * UNIT, 20_000 * UNIT);
        fill(&mut m, input, 25_000 * UNIT);
        let peer = m.hlp_funding_limit.spot_position(Quote);
        assert_ne!(peer, Default::default());
        assert_ne!(m.hlp_funding_limit.spot_position(Base), Default::default());
        m.debt.quote_borrow_index_nad = 3 * NAD as u128;
        m.recognize_interest(Quote).unwrap();
        m.prepare_amm_for_swap(SLOT + 1).unwrap();
        m.freeze_negative_hlp_vaults().unwrap();
        assert_eq!(m.amm.frozen_hlp_mask, 1);
        let mark = spot(&m);
        for flash in [false, true] {
            let mut close = m.clone();
            if flash {
                let quote = close
                    .quote_hlp_flash_recovery(Base, Default::default(), Default::default())
                    .unwrap();
                assert!(quote.full);
                close.begin_hlp_flash_recovery(quote).unwrap();
                close.settle_terminal_hlp_flash(quote, u64::MAX, SLOT + 1).unwrap();
            } else {
                let point = close.pricing_point_before_loss().unwrap();
                let plan = close.prepare_terminal_hlp_waterfall(Base, SLOT + 1, 0, 0).unwrap();
                plan.consume(&mut close, u64::MAX).unwrap();
                close
                    .finalize_amm_socialized_loss_and_observe_risk(SLOT + 1, point)
                    .unwrap();
            }
            close.assert_market_invariants().unwrap();
            assert_eq!(close.hlp_funding_limit.spot_position(Base), Default::default());
            assert_eq!(close.hlp_funding_limit.spot_position(Quote), peer);
            assert_eq!(close.base_hlp_vault.debt_shares, 0);
            assert!(spot(&close).abs_diff(mark) < PRICE_SCALE / 100_000_000);
        }
    }
}
