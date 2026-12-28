// The daily limit on hLP deposit funding, exits that settle funding first, and
// the account extension that adds the limit to an older market.
use super::*;
use crate::state::DEFAULT_HLP_FUNDING_BPS;
use crate::transitions::amm::SwapRequest;
use MarketAsset::{Base, Quote};

const T: u64 = 1_000_000;
const SLOTS_PER_DAY: u64 = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;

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

/// A deposit as the instruction makes it, at `slot`. Returns what it counted.
fn deposit(m: &mut Market, target: MarketAsset, amount: u64, slot: u64) -> Result<u64> {
    let mut n = m.clone();
    n.update_at_slot(slot)?;
    let limit = n.hlp_daily_funding_limit(target)?;
    n.deposit_single_sided(target, amount, 1)?;
    n.finalize_amm_transition_and_observe_risk(slot)?;
    let counted = n.hlp_funding_at_ema(target, amount)?;
    n.record_hlp_deposit_funding(target, amount, slot, limit)?;
    n.assert_market_invariants()?;
    *m = n;
    Ok(counted)
}

fn largest_deposit(m: &Market, target: MarketAsset, slot: u64) -> u64 {
    let (mut low, mut high) = (0, 10_000_000 * T);
    while high - low > T / 100 {
        let mid = low + (high - low) / 2;
        if deposit(&mut m.clone(), target, mid, slot).is_ok() {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

fn swap(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64) {
    let request = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    };
    let mut prepared = request.prepare(m).unwrap();
    prepared.finalize_state(m, slot, 0, Default::default()).unwrap();
}

#[test]
fn hlp_deposits_add_at_most_a_day_of_funding_on_their_own_limit() {
    for target in [Base, Quote] {
        let borrowed = target.opposite();
        let mut m = market(1_000);
        let limit = m.daily_limit_for_side(borrowed, 1_000).unwrap();
        assert!(limit > 100 * T);
        // A day's limit fits, and a token more does not.
        let largest = largest_deposit(&m, target, 2);
        let added = deposit(&mut m, target, largest, 2).unwrap();
        assert!(added <= limit && added + T >= limit, "{added} of {limit}");
        assert_eq!(
            deposit(&mut m.clone(), target, 2 * T, 2).unwrap_err(),
            ErrorCode::HlpDailyLimitExceeded.into()
        );
        // A swap re-hedges the vault and meters nothing.
        let filled = m.hlp_funding_limit.bucket_mut(borrowed).borrowed_bucket;
        swap(&mut m, borrowed, 10_000 * T, 2);
        assert_eq!(m.hlp_funding_limit.bucket_mut(borrowed).borrowed_bucket, filled);
        // Half a day refills half the limit, a day all of it.
        let half = largest_deposit(&m, target, 2 + SLOTS_PER_DAY / 2);
        assert!(half.abs_diff(limit / 2) <= limit / 50, "{half} of {}", limit / 2);
        let day = largest_deposit(&m, target, 2 + SLOTS_PER_DAY);
        assert!(day.abs_diff(limit) <= limit / 50, "{day} of {limit}");
        // An exit frees what its payout counts.
        let receipts = match target {
            Base => m.base_hlp_vault.hlp_supply,
            Quote => m.quote_hlp_vault.hlp_supply,
        };
        let mut exited = m.clone();
        let receipt = exited.withdraw_single_sided(target, receipts / 2).unwrap();
        exited.finalize_amm_transition_and_observe_risk(2).unwrap();
        exited.release_hlp_exit_funding(target, receipt.target_amount_out);
        let freed = largest_deposit(&exited, target, 2);
        assert!(freed.abs_diff(limit / 2) <= limit / 50, "{freed} of {}", limit / 2);
    }
}

/// A swap that pushes the price before a deposit and one that brings it back
/// after: the deposit counts what the vault ends up borrowing at the real
/// price, and an exit that follows frees it again, so the push neither widens
/// the day nor uses it up for others.
#[test]
fn a_push_around_a_deposit_neither_widens_nor_uses_up_the_day() {
    let curve = |m: &Market, asset: MarketAsset| m.curve_reserve(asset).unwrap();
    let debt = |m: &Market, target: MarketAsset| match target {
        Base => m.base_hlp_vault.debt_principal,
        Quote => m.quote_hlp_vault.debt_principal,
    };
    for target in [Base, Quote] {
        let borrowed = target.opposite();
        for push in [200_000 * T, 400_000 * T, 1_000_000 * T] {
            // The deposit's price pushed down, then back.
            let mut m = market(1_000);
            let limit = m.daily_limit_for_side(borrowed, 1_000).unwrap();
            let out_before = curve(&m, borrowed);
            swap(&mut m, target, push, 2);
            let taken = out_before - curve(&m, borrowed);
            let largest = largest_deposit(&m, target, 2);
            let counted = deposit(&mut m, target, largest, 2).unwrap();
            swap(&mut m, borrowed, taken, 2);
            let funding = debt(&m, target);
            assert!(counted <= limit, "{counted} of {limit}");
            assert!(funding <= limit + limit / 50, "push {push}: {funding} for a limit of {limit}");
            // The price pushed up, then back, and the deposit leaves.
            let mut m = market(1_000);
            let in_before = curve(&m, target);
            swap(&mut m, borrowed, push, 2);
            let taken = in_before - curve(&m, target);
            let counted = deposit(&mut m, target, limit / 2, 2).unwrap();
            swap(&mut m, target, taken, 2);
            let receipts = match target {
                Base => m.base_hlp_vault.hlp_supply,
                Quote => m.quote_hlp_vault.hlp_supply,
            };
            let receipt = m.withdraw_single_sided(target, receipts).unwrap();
            m.finalize_amm_transition_and_observe_risk(2).unwrap();
            m.release_hlp_exit_funding(target, receipt.target_amount_out);
            let left = m.hlp_funding_limit.bucket_mut(borrowed).borrowed_bucket;
            assert!(left <= counted / 50, "push {push}: {left} of {counted} left used");
        }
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
