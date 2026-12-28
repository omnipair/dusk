// Independent integer checks on production transitions, with explicit
// post-state observations. These fixtures do not depend on the seed runner.
use super::price_integrity::{guide, hlp_pool_6, stale_hedge_markets};
use super::*;
use crate::state::ProtocolAuctionSplit;

#[test]
fn protocol_lp_and_auction_credits_match_each_step() {
    let mut n = 0;
    for protocol in [0u16, 1, 3333, 5001, 9999, 10000] {
        for buyback in [0u16, 1, 3333, 10000] {
            let mut m = hlp_pool_6(4, 0, 0);
            let mut carry = 0u128;
            for base in [0u64, 1, 2, 3, 9999, 10000, 10001, 1_000_000_001] {
                for surcharge in [0, 13] {
                    let treasury = (u128::from(base) * u128::from(protocol) / 10000) as u64;
                    let lp = base - treasury + surcharge;
                    let numerator = u128::from(treasury) * u128::from(buyback) + carry;
                    let auction = (numerator / 10000) as u64;
                    carry = numerator % 10000;
                    assert_eq!(m.kept_lp_fee(base, protocol).unwrap(), base - treasury);
                    let side = &mut m.base_side;
                    let before = side.fees;
                    side.record_swap_fee_allocation(
                        base,
                        surcharge,
                        protocol,
                        ProtocolAuctionSplit {
                            fee_auction_bps: 10000 - buyback,
                            buyback_auction_bps: buyback,
                        },
                        side.shares.srlp_supply,
                    )
                    .unwrap();
                    let after = &side.fees;
                    assert_eq!(
                        after.swap_protocol_fee_liability - before.swap_protocol_fee_liability,
                        treasury - auction
                    );
                    assert_eq!(
                        after.swap_buyback_fee_liability - before.swap_buyback_fee_liability,
                        auction
                    );
                    assert_eq!(u128::from(after.swap_buyback_remainder_bps), carry);
                    assert_eq!(
                        after.swap_fee_liability + after.unallocated_swap_fee_liability
                            - before.swap_fee_liability
                            - before.unallocated_swap_fee_liability,
                        lp
                    );
                    assert_eq!(
                        after.swap_fee_custody_balance - before.swap_fee_custody_balance,
                        base + surcharge
                    );
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, 384);
    eprintln!("FV_FEES {n}");
}

#[test]
fn depth_and_record_scale_together_at_losses_and_shape_changes() {
    let mut m = hlp_pool_6(4, 0, 0);
    guide(&mut m, 5000);
    let supply = m.base_side.shares.srlp_supply;
    let tail = m.amm.concentrated_curve_cache.tail_liquidity;
    assert!(tail > 100 && supply > 1000);
    // A loss reduces the ceiling and adds precisely the difference to
    // the record. A neutral checkpoint rescales both without a new loss.
    for at_loss in [false, true] {
        for divisor in [supply - 1, supply, supply + 1] {
            for original in [tail / 2, tail, tail + 41] {
                let mut t = m.clone();
                t.oracle.recognized_tail_liquidity = original;
                t.oracle.recognized_ordinary_supply = divisor;
                t.oracle_ceiling_loss = 73;
                let scaled = original * u128::from(supply) / u128::from(divisor);
                let debt = 73u128 * u128::from(supply) / u128::from(divisor);
                let next = if at_loss { scaled.min(tail) } else { scaled };
                t.checkpoint_oracle_risk_depth(at_loss).unwrap();
                assert_eq!(t.oracle.recognized_tail_liquidity, next);
                assert_eq!(t.oracle_ceiling_loss, debt + scaled - next);
                assert_eq!(t.oracle.recognized_ordinary_supply, supply);
                t.checkpoint_oracle_risk_depth(at_loss).unwrap();
                assert_eq!(
                    (t.oracle.recognized_tail_liquidity, t.oracle_ceiling_loss),
                    (next, debt + scaled - next)
                );
            }
        }
    }
    let mut changed = 0;
    for amp in [2, 5, 10, 20] {
        let mut t = m.clone();
        t.oracle.recognized_tail_liquidity = tail / 2 + 1;
        t.oracle_ceiling_loss = tail / 3 + 7;
        let (prior, loss) = (t.oracle.recognized_tail_liquidity, t.oracle_ceiling_loss);
        t.config.amm.peak_amplification_nad = amp * NAD;
        t.apply_concentrated_curve_parameter_update(SLOT).unwrap();
        let new = t.amm.concentrated_curve_cache.tail_liquidity;
        assert_eq!(t.oracle.recognized_tail_liquidity, prior * new / tail);
        assert_eq!(t.oracle_ceiling_loss, loss * new / tail);
        assert_eq!(t.oracle.recognized_ordinary_supply, supply);
        changed += usize::from(new != tail);
    }
    assert_eq!(changed, 4);
    eprintln!("FV_DEPTH 18 {changed}");
}

#[test]
fn funding_is_one_exact_floor_in_borrowed_atoms() {
    let mut n = 0;
    for (base, quote) in [(6, 6), (6, 9), (9, 6), (12, 3), (3, 12)] {
        let mut m = hlp_pool_6(4, 0, 0);
        m.base_side.asset_decimals = base;
        m.quote_side.asset_decimals = quote;
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let (own, other) = if asset == MarketAsset::Base {
                (base, quote)
            } else {
                (quote, base)
            };
            for (x, y) in [(1u128, 1u128), (101, 7), (7, 101), (2000000003, 3000000011)] {
                for amount in [0u64, 1, 2, 7, 10003, 1000001] {
                    // Cancel the market scale before doing the one division.
                    let expected = u128::from(amount) * y * 10u128.pow(other.into()) / (x * 10u128.pow(own.into()));
                    assert_eq!(
                        u128::from(m.hlp_funding_on_basis(asset, amount, (x, y)).unwrap()),
                        expected
                    );
                    n += 1;
                }
            }
            assert!(m.hlp_funding_on_basis(asset, 1, (0, 1)).is_err());
        }
    }
    assert_eq!(n, 240);
    eprintln!("FV_FUNDING {n}");
}

#[test]
fn both_residuals_gate_the_prefix_and_book_rate() {
    let mut counts = [0usize; 4];
    let mut rates = 0;
    for amp in [1, 4, 50] {
        for lambda in [0, 5000] {
            for (_, m) in stale_hedge_markets(amp, lambda) {
                let supply = u128::from(m.base_side.shares.srlp_supply);
                let mut pending = false;
                let mut active = 0;
                for (target, v) in [
                    (MarketAsset::Base, &m.base_hlp_vault),
                    (MarketAsset::Quote, &m.quote_hlp_vault),
                ] {
                    if v.srlp_shares == 0 || m.hlp_frozen(target) {
                        continue;
                    }
                    active += 1;
                    let opposite = target.opposite();
                    let decimals = m.side(opposite).asset_decimals;
                    let unit = 10u128.pow(u32::from(m.amount_decimals().unwrap() - decimals));
                    let reserve = u128::from(m.curve_reserve(opposite).unwrap()) * unit;
                    let claim = reserve * u128::from(v.srlp_shares) / supply;
                    let leg = u128::from(v.hlp_live_reserve(opposite)) * unit;
                    pending |= claim.abs_diff(leg) > reserve.div_ceil(supply) + unit;
                }
                assert_eq!(m.hlp_residual_pending().unwrap(), pending);
                let book = m.ordinary_book().unwrap();
                let needs = book.is_some() && pending;
                assert_eq!(m.ordinary_book_for_share_move(false).is_err(), needs);
                assert!(m.ordinary_book_for_share_move(true).is_ok());
                if active > 0 {
                    counts[2 * usize::from(active == 2) + usize::from(needs)] += 1;
                }
                if let Some(book) = book {
                    for (asset, owned) in [(MarketAsset::Base, book.base_nad), (MarketAsset::Quote, book.quote_nad)] {
                        let unit = 10u128.pow(u32::from(m.amount_decimals().unwrap() - m.side(asset).asset_decimals));
                        let expected = owned * u128::from(NAD) / (u128::from(book.owners) * unit);
                        assert_eq!(m.srlp_exchange_rate_nad(asset).unwrap(), expected);
                        rates += 1;
                    }
                }
            }
        }
    }
    assert!(counts[1] > 0 && counts[3] > 0 && rates > 0, "{counts:?}");
    eprintln!("FV_PREFIX {counts:?} rates={rates}");
}
