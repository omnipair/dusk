// Compare real share moves with integer calculations on observed pre-state
// balances. No quoting or proportional-scaling helper is used as the oracle.
use super::price_integrity::{hlp_pool_6, stale_hedge_markets};
use super::*;

fn unit(m: &Market, a: MarketAsset) -> u128 {
    10u128.pow(u32::from(m.amount_decimals().unwrap() - m.side(a).asset_decimals))
}

fn owners(m: &Market) -> u128 {
    u128::from(m.base_side.shares.srlp_supply - m.base_hlp_vault.srlp_shares - m.quote_hlp_vault.srlp_shares)
}

fn point(m: &Market) -> (u128, u128) {
    let p = m.ordinary_curve_point_nad().unwrap();
    (p.base_reserve, p.quote_reserve)
}

fn check_scale(before: &Market, after: &Market) -> bool {
    let (x, y) = point(before);
    let (a, b) = (owners(before), owners(after));
    assert!(a > 0 && b > 0 && a != b);
    let (u, v) = (x * b / a, y * b / a);
    let inventory = after.ordinary_inventory_point_nad().unwrap();
    let (i, j) = (inventory.base_reserve, inventory.quote_reserve);
    let expected = if u <= i && v <= j {
        (u, v)
    } else if v * i < (j + 1) * u {
        (i, v * i / u)
    } else {
        (u * j / v, j)
    };
    assert_eq!(point(after), expected);
    expected != (u, v)
}

#[test]
fn recorded_share_moves_match_scaled_and_clipped_point() {
    let mut counts = [0usize; 7];
    for amp in [1, 4, 50] {
        for lambda in [0, 5000] {
            for (_, m) in stale_hedge_markets(amp, lambda) {
                let mut before = m.clone();
                let rebuilt = before.rebuild_for_share_move(true).unwrap().is_some();
                let book = before.ordinary_book().unwrap().unwrap();
                let (x, y) = (book.base_nad, book.quote_nad);
                let s = u128::from(book.owners);
                let (u, v) = (unit(&before, MarketAsset::Base), unit(&before, MarketAsset::Quote));
                // Frozen shares participate in the book, but do not own the priced point.
                let frozen = u128::from(before.hlp_frozen(MarketAsset::Base))
                    * u128::from(before.base_hlp_vault.srlp_shares)
                    + u128::from(before.hlp_frozen(MarketAsset::Quote))
                        * u128::from(before.quote_hlp_vault.srlp_shares);
                let priced = owners(&before);
                assert_eq!(s, priced + frozen);
                counts[6] += usize::from(frozen != 0);
                let n = (s / 173).max(1);
                let mut reduced = before.clone();
                let exit = reduced.remove_liquidity_with(n.try_into().unwrap(), true).unwrap();
                assert_eq!(owners(&reduced), priced - n);
                let payout = (x * n / (s * u), y * n / (s * v));
                assert_eq!(
                    (u128::from(exit.base_amount_out), u128::from(exit.quote_amount_out)),
                    payout
                );
                counts[2] += usize::from(check_scale(&before, &reduced));
                let full = m.clone().remove_liquidity_with_prefix(n.try_into().unwrap()).unwrap();
                assert_eq!(
                    (full.base_amount_out, full.quote_amount_out),
                    (exit.base_amount_out, exit.quote_amount_out)
                );
                for (asset, paid) in [(MarketAsset::Base, payout.0), (MarketAsset::Quote, payout.1)] {
                    let estimate = before.srlp_exchange_rate_nad(asset).unwrap() * n / u128::from(NAD);
                    assert!(estimate <= paid && paid - estimate <= n.div_ceil(u128::from(NAD)));
                    counts[4] += 1;
                }
                counts[usize::from(rebuilt)] += 1;
                counts[5] += 1;
                if before.amm.frozen_hlp_mask != 0 {
                    let refused = m.clone().add_liquidity_with_prefix(13_000_003, 19_000_009);
                    assert!(matches!(refused, Err(e) if format!("{e:?}").contains("HlpSettlementUnavailable")));
                    continue;
                }
                let (cx, cy) = (13_000_003u128, 19_000_009u128);
                let bought = (cx * u * s / x).min(cy * v * s / y);
                let expected = ((x * bought).div_ceil(u * s), (y * bought).div_ceil(v * s));
                let mut increased = before.clone();
                let entry = increased.add_liquidity_with(cx as u64, cy as u64, true).unwrap();
                assert_eq!(
                    (
                        u128::from(entry.base_reserve_credit),
                        u128::from(entry.quote_reserve_credit)
                    ),
                    expected
                );
                let credited = match before.protected_recenter_value(MarketAsset::Quote, true).unwrap() {
                    Some((reserve, bucket)) => bought * reserve / (reserve + bucket),
                    None => bought,
                };
                assert_eq!(u128::from(entry.srlp_amount), credited);
                assert_eq!(owners(&increased), priced + credited);
                counts[3] += usize::from(check_scale(&before, &increased));
                let full = m.clone().add_liquidity_with_prefix(cx as u64, cy as u64).unwrap();
                assert_eq!(
                    (full.base_reserve_credit, full.quote_reserve_credit, full.srlp_amount),
                    (entry.base_reserve_credit, entry.quote_reserve_credit, entry.srlp_amount)
                );
            }
        }
    }
    eprintln!("FV_MOVE {counts:?}");
    assert_eq!(counts, [84, 204, 8, 24, 576, 288, 12]);
    assert!(counts[0] > 0 && counts[1] > 0 && counts[2] + counts[3] > 0);
}

#[test]
fn locked_supply_restarts_without_a_second_seed() {
    let lock = crate::constants::MIN_LIQUIDITY;
    for amount in [1_001u64, 1_002, 1_999, 2_000, 2_001, 100_000_001] {
        let mut m = hlp_pool_6(1, 0, 0);
        *m.amm = AmmState::default();
        m.risk = Risk::default();
        for a in [MarketAsset::Base, MarketAsset::Quote] {
            let side = m.side_mut(a);
            side.reserves = Default::default();
            side.shares.srlp_supply = lock;
        }
        assert!(m.awaits_first_liquidity());
        let junior = m.tranches.junior_reserve_shares;
        let preview = m.preview_add_liquidity_with(amount, amount, false).unwrap();
        assert_eq!((preview.srlp_supply, preview.srlp_amount), (amount, amount - lock));
        let entry = m.add_liquidity(amount, amount).unwrap();
        assert_eq!((entry.srlp_supply, entry.srlp_amount), (amount, amount - lock));
        assert_eq!(m.tranches.junior_reserve_shares, junior);
        assert_eq!(m.base_side.shares.srlp_supply, amount);
        assert_eq!(m.quote_side.shares.srlp_supply, amount);
    }
    eprintln!("FV_RESET 6");
}

#[test]
fn reconstruct_ownership_and_funding_from_legs() {
    let scale = 10u128.pow(18);
    let mut counts = [0usize; 4];
    for amp in [1, 4, 50] {
        for lambda in [0, 5000] {
            let mut markets = stale_hedge_markets(amp, lambda);
            if lambda == 0 {
                for (b, q) in [(300_000, 0), (0, 300_000), (300_000, 30_000)] {
                    for later in [SLOT + 5_000, SLOT + 216_000] {
                        let mut added = hlp_pool_6(amp, b, q);
                        added.accrue_interest_to_slot(later).unwrap();
                        added.update_at_slot(later).unwrap();
                        assert!(added.hlp_funding_accrued().unwrap());
                        markets.push(("unpaid".into(), added));
                    }
                }
            }
            for (_, m) in markets {
                let (state, mark) = m.integrated_curve_state_with_mark_nad().unwrap();
                let db = state.quote_hlp_base_debt;
                let dq = state.base_hlp_quote_debt;
                let b = m.hlp_frozen(MarketAsset::Base);
                let q = m.hlp_frozen(MarketAsset::Quote);
                let x = state
                    .ordinary_base
                    .checked_add_signed(state.ordinary_base_book_offset)
                    .unwrap()
                    + u128::from(q) * db;
                let y = state
                    .ordinary_quote
                    .checked_add_signed(state.ordinary_quote_book_offset)
                    .unwrap()
                    + u128::from(b) * dq;
                assert_eq!(state.ownership_basis().unwrap(), (x, y));
                let due = |frozen: bool, shares: u64, debt: u128, amount: u64, asset: MarketAsset| {
                    if frozen || shares == 0 {
                        0
                    } else {
                        debt.saturating_sub(u128::from(amount) * unit(&m, asset))
                    }
                };
                let dx = due(
                    q,
                    m.quote_hlp_vault.srlp_shares,
                    db,
                    m.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base),
                    MarketAsset::Base,
                );
                let dy = due(
                    b,
                    m.base_hlp_vault.srlp_shares,
                    dq,
                    m.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote),
                    MarketAsset::Quote,
                );
                let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
                let price = mark.map(|(_, p)| p).unwrap_or(spot);
                let book = m.ordinary_book().unwrap().unwrap();
                let expected_x = x - (dy * scale).div_ceil(price) + dx;
                let expected_y = y + dy - (dx * price).div_ceil(scale);
                assert_eq!((book.base_nad, book.quote_nad), (expected_x, expected_y));
                counts[usize::from(dx > 0 || dy > 0)] += 1;
                let basis = if lambda == 0 {
                    let cache = m.amm.concentrated_curve_cache;
                    let geometry = cache.geometry().unwrap();
                    let point_at = |p| {
                        geometry
                            .point_at_price_e18_prevalidated(p, cache.tail_liquidity)
                            .unwrap()
                    };
                    let current = point_at(spot);
                    let ema = point_at(m.risk.base_price_ema_e18);
                    (
                        x + ema.base_reserve - current.base_reserve,
                        y + ema.quote_reserve - current.quote_reserve,
                    )
                } else {
                    (0, 0)
                };
                for asset in [MarketAsset::Base, MarketAsset::Quote] {
                    let base = asset == MarketAsset::Base;
                    let expected = if lambda > 0 {
                        (
                            scale,
                            if base {
                                m.risk.base_price_ema_e18
                            } else {
                                m.risk.quote_price_ema_e18
                            },
                        )
                    } else if base {
                        basis
                    } else {
                        (basis.1, basis.0)
                    };
                    assert_eq!(m.hlp_basis_at_ema(asset).unwrap(), expected);
                    for amount in [1u64, 31, 100_003] {
                        let predicted = u128::from(amount) * unit(&m, asset) * expected.1
                            / (expected.0 * unit(&m, asset.opposite()));
                        assert_eq!(u128::from(m.hlp_funding_at_ema(asset, amount).unwrap()), predicted);
                        let limit = u64::try_from(predicted).unwrap();
                        let mut measured = m.clone();
                        measured.hlp_funding_limit.base = Default::default();
                        measured.hlp_funding_limit.quote = Default::default();
                        if limit > 0 {
                            let mut refused = measured.clone();
                            assert!(
                                matches!(refused.record_hlp_deposit_funding(asset,amount,SLOT,limit-1), Err(e) if format!("{e:?}").contains("HlpDailyLimitExceeded"))
                            );
                        }
                        measured.record_hlp_deposit_funding(asset, amount, SLOT, limit).unwrap();
                        let buckets = |m: &Market| {
                            (
                                m.hlp_funding_limit.base.borrowed_bucket,
                                m.hlp_funding_limit.quote.borrowed_bucket,
                            )
                        };
                        assert_eq!(buckets(&measured), if base { (0, limit) } else { (limit, 0) });
                        measured.release_hlp_exit_funding(asset, amount);
                        assert_eq!(buckets(&measured), (0, 0));
                        counts[2 + usize::from(lambda > 0)] += 1;
                    }
                }
            }
        }
    }
    eprintln!("FV_BASIS {counts:?}");
    assert_eq!(counts[..2], [288, 18]);
    assert_eq!(counts[2..], [972, 864]);
}

#[test]
fn slot_eligibility_and_each_vault_charge() {
    let scale = 10u128.pow(18);
    let mut counts = [0usize; 3];
    for (b, q) in [(100_000, 0), (0, 100_000), (100_000, 200_000)] {
        for part in [0u64, 1, 2, 3] {
            let mut m = hlp_pool_6(4, b, q);
            for v in [&mut m.base_hlp_vault, &mut m.quote_hlp_vault] {
                v.fee_slot = 777;
                v.fee_slot_supply = v.hlp_supply * part / 3;
            }
            let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
            for slot in [777u64, 778] {
                let (eligible, omitted) = m.swap_fee_eligibility(slot).unwrap();
                let mut excluded = 0;
                let mut used = [0u128; 2];
                for (i, v) in [&m.base_hlp_vault, &m.quote_hlp_vault].into_iter().enumerate() {
                    let live = u128::from(v.hlp_supply);
                    let shares = u128::from(v.srlp_shares);
                    used[i] = if slot == v.fee_slot && live > 0 {
                        shares * u128::from(v.fee_slot_supply) / live
                    } else {
                        shares
                    };
                    excluded += shares - used[i];
                }
                let supply =
                    u128::from(m.base_side.shares.srlp_supply - m.base_side.shares.forfeited_srlp_supply) - excluded;
                assert_eq!(u128::from(omitted), excluded);
                assert_eq!(u128::from(eligible.srlp_supply), supply);
                assert_eq!(
                    used,
                    [
                        u128::from(eligible.base_hlp_srlp_shares),
                        u128::from(eligible.quote_hlp_srlp_shares)
                    ]
                );
                for input in [MarketAsset::Base, MarketAsset::Quote] {
                    let junior = &m.side(input).fees.junior;
                    for rounds in [0u64, 1, 2] {
                        let mut owed = [0u128; 2];
                        for (i, target) in [MarketAsset::Base, MarketAsset::Quote].into_iter().enumerate() {
                            if [b, q][i] == 0 {
                                continue;
                            }
                            let loss = unit(&m, target) + 3;
                            let cost = if target == input {
                                loss
                            } else if target == MarketAsset::Base {
                                (loss * spot.max(m.risk.base_price_ema_e18)).div_ceil(scale)
                            } else {
                                (loss * scale)
                                    .div_ceil(spot)
                                    .max((loss * m.risk.quote_price_ema_e18).div_ceil(scale))
                            };
                            owed[i] = cost.div_ceil(unit(&m, input)) * u128::from(rounds);
                        }
                        for credit in [1u64, 337, 5_008, 100_000_007] {
                            for protocol in [0u16, 3333, 10_000] {
                                let fee = (u128::from(credit).saturating_sub(owed[0] + owed[1])
                                    * u128::from(m.config.swap_fee_bps))
                                .div_ceil(10_000);
                                let kept = fee - fee * u128::from(protocol) / 10_000;
                                let senior = if junior.initialized {
                                    kept * (10_000 - u128::from(junior.income_share_bps)) / 10_000
                                } else {
                                    kept
                                };
                                let den = (supply - u128::from(junior.reserve_shares)).max(1);
                                let expected = [0, 1].map(|i| owed[i].saturating_sub(senior * used[i] / den));
                                let result = m
                                    .trade_rounding(input, credit, rounds, protocol, spot, eligible)
                                    .unwrap();
                                assert_eq!(
                                    [u128::from(result.base_vault), u128::from(result.quote_vault)],
                                    expected
                                );
                                counts[rounds as usize] += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!("FV_SLOT {counts:?}");
    assert_eq!(counts, [576, 576, 576]);
}
