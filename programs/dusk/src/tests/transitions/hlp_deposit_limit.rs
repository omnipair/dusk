// Legacy market extensions, current admission and indexed funding on exit.
use super::*;
use crate::state::DEFAULT_HLP_FUNDING_BPS;
use crate::transitions::amm::SwapRequest;
use MarketAsset::{Base, Quote};

const T: u64 = 1_000_000;


fn market(limit_bps: u16) -> Market {
    let mut m = Market::current_layout();
    [m.base_side.asset_decimals, m.quote_side.asset_decimals] = [6, 6];
    m.debt.base_borrow_index_nad = NAD as u128;
    m.debt.quote_borrow_index_nad = NAD as u128;
    m.add_liquidity(1_000_000 * T, 1_000_000 * T).unwrap();
    m.finalize_amm_transition_and_observe_risk(1).unwrap();
    m.hlp_funding_limit.max_daily_bps = limit_bps;
    m
}

#[test]
fn legacy_usage_is_never_an_inventory_balance_or_an_admission_gate() {
    for target in [Base, Quote] {
        let mut m = market(1);
        m.config.swap_fee_bps = 30;
        for side in [Base, Quote] {
            let bucket = m.hlp_funding_limit.bucket_mut(side);
            bucket.borrowed_bucket = 98_765 * T;
            bucket.last_decay_slot = 123;
            bucket.decay_remainder_ms = 3;
            assert_eq!(m.hlp_funding_limit.spot_position(side), Default::default());
        }
        m.update_at_slot(2).unwrap();
        for _ in 0..2 {
            m.deposit_single_sided(target, 50_000 * T, 1).unwrap();
            m.finalize_amm_transition_and_observe_risk(2).unwrap();
        }
        assert!(m.clone().deposit_single_sided(target, 10_000_000 * T, 1).is_err());
        let mut prepared = SwapRequest {
            current_slot: 2, current_unix_timestamp: 0, asset_in: target,
            reserve_credit: 10_000 * T, protocol_fee_bps: 0,
        }.prepare(&mut m).unwrap();
        let fills = prepared.quote.fee.spot_fills;
        prepared.finalize_state(&mut m,2,0,Default::default()).unwrap();
        let ledger = m.hlp_funding_limit;
        assert!(ledger.has_spot_ledger());
        assert_eq!(ledger.spot_position(target.opposite()),Default::default());
        assert_eq!(ledger.spot_position(target).amount(target), i128::from(fills.input[target.code() as usize]));
        let mut bytes = Vec::new();
        m.try_serialize(&mut bytes).unwrap();
        assert_eq!(bytes.len(), 8 + Market::INIT_SPACE);
        let back = Market::try_deserialize(&mut bytes.as_slice()).unwrap();
        assert_eq!(back.hlp_funding_limit.spot_position(target),ledger.spot_position(target));
        back.assert_market_invariants().unwrap();
    }
}

#[test]
fn an_older_market_account_is_extended_once() {
    let m = market(0);
    let mut bytes = Vec::new();
    m.try_serialize(&mut bytes).unwrap();
    assert_eq!(bytes.len(), 8 + Market::INIT_SPACE);
    let old = bytes[..bytes.len() - Market::APPENDED_SPACE].to_vec();
    assert!(Market::try_deserialize(&mut old.as_slice()).is_err());
    let appended = Market::appended_fields(&old).unwrap();
    assert_eq!(appended.max_daily_bps, DEFAULT_HLP_FUNDING_BPS);
    assert_eq!(Market::APPENDED_SPACE, 130);
    let mut legacy = vec![0u8; 114];
    legacy[..2].copy_from_slice(&3_000u16.to_le_bytes());
    assert_eq!(appended.try_to_vec().unwrap(), legacy);
    assert_eq!(appended.risk, crate::state::OperatorRiskOverrides::default());
    assert_eq!(appended.base.borrowed_bucket + appended.quote.borrowed_bucket, 0);
    assert_eq!(
        Market::appended_fields(&bytes).err().unwrap(),
        ErrorCode::MarketAlreadyExtended.into()
    );
    let mut other = old.clone();
    other[0] ^= 1;
    assert!(Market::appended_fields(&other).is_err());
    let mut extended = old;
    extended.extend(appended.try_to_vec().unwrap());
    extended.extend([0_u8; 16]);
    let back = Market::try_deserialize(&mut extended.as_slice()).unwrap();
    assert_eq!(back.hlp_funding_limit.max_daily_bps, DEFAULT_HLP_FUNDING_BPS);
    assert_eq!(back.oracle_ceiling_loss, 0);
}

/// Unpaid interest of a fifth to nine tenths of a vault's debt, in pools where
/// ordinary LPs hold 7% or 3%. An exit's sale on the curve is refused there;
/// settling the funding first, as a swap does, lets every exit through and
/// keeps the price.
#[test]
fn an_exit_settles_the_vaults_funding_without_a_sale() {
    let mut refused = 0;
    for rounds in [3, 8] {
        let mut m = Market::current_layout();
        [m.base_side.asset_decimals, m.quote_side.asset_decimals] = [6, 6];
        m.debt.base_borrow_index_nad = NAD as u128;
        m.debt.quote_borrow_index_nad = NAD as u128;
        m.add_liquidity(10_000 * T, 10_000 * T).unwrap();
        m.finalize_amm_transition_and_observe_risk(1).unwrap();
        m.config.swap_fee_bps = 25;
        let fill = |m: &mut Market, target: MarketAsset| {
            let (mut low, mut high) = (0, 1_000_000_000 * T);
            while high - low > T {
                let mid = low + (high - low) / 2;
                let mut n = m.clone();
                let fits = n.deposit_single_sided(target, mid, 1).is_ok()
                    && n.finalize_amm_transition_and_observe_risk(1).is_ok();
                if fits { low = mid } else { high = mid }
            }
            m.deposit_single_sided(target, low, 1).unwrap();
            m.finalize_amm_transition_and_observe_risk(1).unwrap();
        };
        fill(&mut m, Base);
        for _ in 0..rounds {
            fill(&mut m, Quote);
            fill(&mut m, Base);
        }
        for rise in [20, 50, 90] {
            let mut g = m.clone();
            g.debt.quote_borrow_index_nad = g.debt.quote_borrow_index_nad * (100 + rise) / 100;
            g.debt.base_borrow_index_nad = g.debt.base_borrow_index_nad * (100 + rise) / 100;
            g.recognize_interest(Quote).unwrap();
            g.recognize_interest(Base).unwrap();
            let price = g.current_concentrated_spot_price_e18().unwrap().unwrap();
            for target in [Base, Quote] {
                let receipts = match target {
                    Base => g.base_hlp_vault.hlp_supply,
                    Quote => g.quote_hlp_vault.hlp_supply,
                };
                refused += usize::from(g.clone().withdraw_single_sided(target, receipts).is_err());
                let mut n = g.clone();
                let [base, quote] = n.settle_hlp_funding().unwrap().expect("funding is owed");
                assert!(base.interest_paid > 0 && quote.interest_paid > 0);
                assert!(n.settle_hlp_funding().unwrap().is_none());
                let spot = n.current_concentrated_spot_price_e18().unwrap().unwrap();
                assert!(spot.abs_diff(price) <= price / 1_000_000_000, "{price} -> {spot}");
                for part in [10, 100] {
                    let mut e = n.clone();
                    e.withdraw_single_sided(target, receipts * part / 100)
                        .unwrap_or_else(|err| panic!("rounds {rounds} +{rise}% {target:?} {part}%: {err:?}"));
                    e.finalize_amm_transition_and_observe_risk(1).unwrap();
                    e.assert_market_invariants().unwrap();
                }
            }
        }
    }
    assert!(refused >= 6, "only {refused} exits needed the settlement");
}
