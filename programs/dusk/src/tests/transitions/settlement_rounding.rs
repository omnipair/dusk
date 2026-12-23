use super::*;
use crate::state::{AmmConfig, LeveragePosition};
use crate::transitions::{
    amm::{PreparedSwap, SwapRequest},
    liquidity::SwapCashPolicy,
    empty_position, LeverageCollateralFee, LeverageSwapFeeCredit,
};
use MarketAsset::{Base, Quote};

const PROTOCOL_BPS: u16 = 2_000;
const SLOT: u64 = 2;

struct Shape {
    decimals: [u8; 2],
    pool: [u64; 2],
    index: u128,
    /// Each vault's deposit as a fraction of its reserve; zero for no vault.
    vaults: [u64; 2],
    fee_bps: u16,
    compounding_bps: u16,
    amplification: u64,
    junior_bps: u16,
    /// How many times the reserves behind each srLP share have grown.
    grown: u64,
    /// The share of each reserve sold into the market after it was set up, so
    /// that spot runs ahead of the price EMA.
    pushed: Option<(MarketAsset, u64)>,
}

/// An eight-decimal $100,000 base against a six-decimal dollar.
const BTC: Shape = Shape {
    decimals: [8, 6],
    pool: [1_001_370_123, 1_001_370_000_077],
    index: 1_037_000_000,
    vaults: [23, 200],
    fee_bps: 25,
    compounding_bps: 2_500,
    amplification: 1,
    junior_bps: 5_000,
    grown: 1,
    pushed: None,
};

fn build(shape: &Shape) -> Market {
    let mut market = Market::current_layout();
    [market.base_side.asset_decimals, market.quote_side.asset_decimals] = shape.decimals;
    market.debt.base_borrow_index_nad = shape.index;
    market.debt.quote_borrow_index_nad = shape.index;
    market.add_liquidity(shape.pool[0], shape.pool[1]).unwrap();
    market.finalize_amm_transition_and_observe_risk(1).unwrap();
    for (asset, pool) in [(Base, shape.pool[0]), (Quote, shape.pool[1])] {
        market.side_mut(asset).credit_reserve(pool * (shape.grown - 1), true).unwrap();
    }
    market.checkpoint_amm_neutral_inventory_raw(1, None).unwrap();
    for (target, pool, part) in [(Base, shape.pool[0], shape.vaults[0]), (Quote, shape.pool[1], shape.vaults[1])] {
        if part > 0 {
            market.deposit_single_sided(target, pool * shape.grown / part, 1).unwrap();
            market.finalize_amm_transition_and_observe_risk(1).unwrap();
        }
    }
    market.tranche_policy.junior_income_share_bps = shape.junior_bps;
    for side in [&mut market.base_side, &mut market.quote_side] {
        side.fees.junior.income_share_bps = shape.junior_bps;
    }
    assert!(market.tranches.junior_reserve_shares > 0);
    market.config.swap_fee_bps = shape.fee_bps;
    market.config.amm = AmmConfig { compounding_fee_bps: shape.compounding_bps, ..AmmConfig::default() };
    if shape.amplification > 1 {
        market.config.amm.peak_amplification_nad = shape.amplification * NAD;
        market.config.amm.core_half_width_bps = 150;
        market.config.amm.fade_width_bps = 475;
    }
    market.checkpoint_amm_neutral_inventory_raw(1, None).unwrap();
    let market = ready(&market);
    match shape.pushed {
        Some((asset, part)) => swap(&market, asset, market.curve_reserve(asset).unwrap() / part).unwrap().0,
        None => market,
    }
}

/// The steps every instruction takes before it trades or enters.
fn ready(market: &Market) -> Market {
    let mut market = market.clone();
    market.accrue_interest_to_slot(SLOT).unwrap();
    market.prepare_amm_for_swap(SLOT).unwrap();
    market.advance_one_amm_controller_target(SLOT).unwrap();
    market.checkpoint_hlp_vaults().unwrap();
    market.observe_current_risk(SLOT).unwrap();
    market
}

fn prepare(market: &mut Market, asset_in: MarketAsset, amount: u64, policy: SwapCashPolicy) -> Result<Box<PreparedSwap>> {
    SwapRequest {
        current_slot: SLOT,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: PROTOCOL_BPS,
    }
    .prepare_with_cash_policy(market, policy)
}

fn swap(market: &Market, asset_in: MarketAsset, amount: u64) -> Option<(Market, u64)> {
    let mut market = ready(market);
    let mut prepared = prepare(&mut market, asset_in, amount, SwapCashPolicy::Spot).ok()?;
    let out = prepared.quote.amount_out;
    prepared.finalize_state(&mut market, SLOT, PROTOCOL_BPS, Default::default()).ok()?;
    market.assert_market_invariants().unwrap();
    Some((market, out))
}

fn enter(market: &Market, target: MarketAsset, amount: u64) -> Option<(Market, u64)> {
    let mut market = ready(market);
    let receipt = market.deposit_single_sided(target, amount, 1).ok()?;
    market.finalize_amm_transition_and_observe_risk(SLOT).ok()?;
    market.assert_market_invariants().unwrap();
    Some((market, receipt.hlp_amount))
}

fn leave(market: &Market, target: MarketAsset, hlp: u64) -> Option<(Market, u64)> {
    let mut market = ready(market);
    let receipt = market.withdraw_single_sided(target, hlp).ok()?;
    market.finalize_amm_transition_and_observe_risk(SLOT).ok()?;
    market.assert_market_invariants().unwrap();
    Some((market, receipt.target_amount_out))
}

/// A two times position on `margin` of the debt asset.
fn open(market: &Market, debt: MarketAsset, margin: u64) -> Option<(Market, LeveragePosition)> {
    let mut market = ready(market);
    let mut position = empty_position();
    let prepared = prepare(&mut market, debt, 2 * margin, SwapCashPolicy::Borrow { asset: debt, amount: margin }).ok()?;
    let quote = prepared.leverage_quote();
    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, quote.fee_credit).unwrap();
    let key = Pubkey::new_unique;
    market
        .open_leverage(&mut position, key(), key(), key(), key(), Pubkey::default(), 0, debt, margin, 20_000,
            quote.amount_out, prepared, credit, 0, SLOT, 255, PROTOCOL_BPS, Default::default(), LeverageCollateralFee::default())
        .ok()?;
    market.assert_market_invariants().unwrap();
    Some((market, position))
}

fn close(market: &Market, position: &mut LeveragePosition, close_bps: u16) -> Result<(Market, u64)> {
    let mut market = ready(market);
    let debt_asset = position.debt_asset()?;
    let slice = market.leverage_close_slice(position, close_bps)?;
    let full = close_bps == BPS_DENOMINATOR;
    let policy = SwapCashPolicy::Close {
        debt_asset,
        debt_shares: position.debt_shares,
        debt_principal: position.debt_principal,
        shares_to_burn: slice.debt_shares,
        full,
    };
    let prepared = prepare(&mut market, debt_asset.opposite(), slice.collateral_amount, policy)?;
    let quote = prepared.leverage_quote();
    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, quote.fee_credit)?;
    let fee = LeverageCollateralFee::default();
    let receipt = if full {
        market.close_leverage(position, 0, prepared, credit, PROTOCOL_BPS, Default::default(), SLOT, fee)?
    } else {
        market.partial_close_leverage(position, close_bps, 0, prepared, credit, PROTOCOL_BPS, Default::default(), SLOT, 0, fee)?
    };
    market.assert_market_invariants()?;
    Ok((market, receipt.residual))
}

/// Partial flash rescues of a vault, by anyone, for as long as it has a gap and
/// at most `times`. Returns the caller's cash, base first.
fn rescue(market: &Market, target: MarketAsset, times: u64) -> Option<(Market, [i64; 2])> {
    let mut market = ready(market);
    let fee = LeverageCollateralFee::default();
    let mut cash = [0, 0];
    for _ in 0..times {
        let mut next = market.clone();
        let Ok((quote, settlement)) = next.price_hlp_flash_recovery(target, fee, fee) else { break };
        assert!(!quote.full);
        next.begin_hlp_flash_recovery(quote).ok()?;
        next.settle_hlp_flash_recovery(quote, settlement, SLOT).ok()?;
        next.assert_market_invariants().unwrap();
        cash[usize::from(target == Quote)] += quote.collateral_credit as i64;
        cash[usize::from(target == Base)] -= quote.payment as i64;
        market = next;
    }
    (cash != [0, 0]).then_some((market, cash))
}

/// Who owns what, at one fixed price and without flooring to atoms.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Owner {
    BaseVault,
    QuoteVault,
    Senior,
    Junior,
}

const OWNERS: [Owner; 4] = [Owner::BaseVault, Owner::QuoteVault, Owner::Senior, Owner::Junior];

fn shares_outside_vaults(market: &Market) -> u64 {
    market.yield_eligible_srlp_supply().unwrap() - market.base_hlp_vault.srlp_shares - market.quote_hlp_vault.srlp_shares
}

/// Every swap fee an owner has ever been given in `asset`, in atoms. Fees are
/// booked in whole atoms and every class carries fractions of one, which a
/// later trade can complete, so they count too.
fn fees(market: &Market, owner: Owner, asset: MarketAsset) -> f64 {
    const Q64: f64 = 18_446_744_073_709_551_616.0;
    let side = market.side(asset);
    let junior = &side.fees.junior;
    // The fraction of an atom the split still owes junior, which every senior
    // share holds a part of until a later fee settles it.
    let owed_junior = f64::from(junior.carry.swap_remainder_bps) / 10_000.0;
    let senior = (market.yield_eligible_srlp_supply().unwrap() - market.tranches.junior_reserve_shares) as f64;
    let owed_by = |shares: u64| owed_junior * shares as f64 / senior;
    let vault = |vault: &HlpVault| {
        let (checkpoint, index, waiting, carried, spread) = match asset {
            Base => (
                vault.base_swap_fee_checkpoint_q64,
                vault.base_swap_fee_growth_index_q64,
                vault.unallocated_base_swap_fee_amount,
                vault.base_swap_fee_remainder_q64,
                vault.base_swap_fee_growth_remainder_scaled,
            ),
            Quote => (
                vault.quote_swap_fee_checkpoint_q64,
                vault.quote_swap_fee_growth_index_q64,
                vault.unallocated_quote_swap_fee_amount,
                vault.quote_swap_fee_remainder_q64,
                vault.quote_swap_fee_growth_remainder_scaled,
            ),
        };
        let since = (side.fees.swap_fee_growth_index_q64 - checkpoint) as f64 / Q64 * vault.srlp_shares as f64;
        index as f64 / Q64 * vault.hlp_supply as f64 + waiting as f64 + (carried as f64 + spread as f64) / Q64 + since
            - owed_by(vault.srlp_shares)
    };
    match owner {
        Owner::BaseVault => vault(&market.base_hlp_vault),
        Owner::QuoteVault => vault(&market.quote_hlp_vault),
        Owner::Senior => {
            let shares = shares_outside_vaults(market) - market.tranches.junior_reserve_shares;
            side.fees.swap_fee_growth_index_q64 as f64 / Q64 * shares as f64
                + side.fees.swap_fee_growth_remainder_scaled as f64 / Q64
                - owed_by(shares)
        }
        Owner::Junior => {
            junior.swap_growth_q64 as f64 / Q64 * market.tranches.junior_receipt_supply as f64
                + junior.swap_remainder as f64 / Q64
                + owed_junior
        }
    }
}

struct Mark(f64);

impl Mark {
    fn value(&self, market: &Market, asset: MarketAsset, atoms: f64) -> f64 {
        let nad = market.normalize_amount(1, market.side(asset).asset_decimals).unwrap() as f64;
        atoms * nad * if asset == Base { self.0 } else { 1.0 }
    }

    /// An atom of the token whose atom is worth more.
    fn coarse(&self, market: &Market) -> f64 {
        self.value(market, Base, 1.0).max(self.value(market, Quote, 1.0))
    }

    fn pair(&self, market: &Market, base: f64, quote: f64) -> f64 {
        self.value(market, Base, base) + self.value(market, Quote, quote)
    }

    fn vault(&self, market: &Market, target: MarketAsset) -> f64 {
        let vault = if target == Base { &market.base_hlp_vault } else { &market.quote_hlp_vault };
        let share = vault.srlp_shares as f64 / market.base_side.shares.srlp_supply as f64;
        let debt = Debt::shares_to_debt(vault.debt_shares, market.debt.borrow_index(target.opposite())).unwrap() as f64;
        let claim = |asset| market.curve_reserve(asset).unwrap() as f64 * share;
        self.pair(market, claim(Base), claim(Quote)) - self.value(market, target.opposite(), debt)
    }

    fn holdings(&self, market: &Market, owner: Owner) -> f64 {
        // The srLP outside the vaults, which senior and junior hold together.
        let shares = shares_outside_vaults(market) as f64;
        let junior = market.tranches.junior_reserve_shares as f64;
        let principal = |part: f64| {
            let backed = |asset| market.curve_reserve(asset).unwrap() as f64 - market.hlp_live_reserve(asset).unwrap() as f64;
            (self.pair(market, backed(Base), backed(Quote)) - self.vault(market, Base) - self.vault(market, Quote)) * part / shares
        };
        self.pair(market, fees(market, owner, Base), fees(market, owner, Quote))
            + match owner {
                Owner::BaseVault => self.vault(market, Base),
                Owner::QuoteVault => self.vault(market, Quote),
                Owner::Senior => principal(shares - junior),
                Owner::Junior => principal(junior),
            }
    }

    /// What the best group of owners makes when one of them trades: the cash,
    /// and every class that gained. The caller leaves the losing classes out.
    fn best_group_gain(&self, before: &Market, after: &Market, cash: f64) -> f64 {
        let gains = OWNERS.map(|owner| (self.holdings(after, owner) - self.holdings(before, owner)).max(0.0));
        cash + gains.iter().sum::<f64>()
    }
}

const ROUND_TRIPS: usize = 8;

/// Everything a caller can do again and again and end holding only tokens:
/// enter and leave, trade there and back, open and close in one part or
/// several, rescue a vault, trade around a rescue, add and remove srLP.
/// Returns the market and the caller's cash, base first.
fn round_trip(market: &Market, kind: u64, asset: MarketAsset, amount: u64, part: u64) -> Option<(Market, [i64; 2])> {
    let own = |cash: i64| if asset == Base { [cash, 0] } else { [0, cash] };
    match kind {
        5 => return rescue(market, asset, 1 + part % 3),
        6 => {
            let (market, out) = swap(market, asset, amount)?;
            let (market, [base, quote]) = rescue(&market, [Base, Quote][(part % 2) as usize], 1)?;
            let (market, back) = swap(&market, asset.opposite(), out)?;
            let [own_base, own_quote] = own(back as i64 - amount as i64);
            return Some((market, [base + own_base, quote + own_quote]));
        }
        7 => {
            let mut market = ready(market);
            let other = u128::from(amount) * u128::from(market.curve_reserve(asset.opposite()).unwrap());
            let other = u64::try_from(other.div_ceil(u128::from(market.curve_reserve(asset).unwrap()))).ok()?;
            let [base, quote] = if asset == Base { [amount, other] } else { [other, amount] };
            let added = market.add_liquidity(base, quote).ok()?;
            let removed = market.remove_liquidity(added.srlp_amount).ok()?;
            market.finalize_amm_transition_and_observe_risk(SLOT).ok()?;
            market.assert_market_invariants().unwrap();
            let net = |out: u64, paid: u64| out as i64 - paid as i64;
            return Some((market, [net(removed.base_amount_out, added.base_reserve_credit), net(removed.quote_amount_out, added.quote_reserve_credit)]));
        }
        _ => {}
    }
    let (market, back) = match kind {
        0 => {
            let (market, hlp) = enter(market, asset, amount)?;
            leave(&market, asset, hlp)?
        }
        1 => {
            let (market, out) = swap(market, asset, amount)?;
            swap(&market, asset.opposite(), out)?
        }
        _ => {
            let (mut market, mut position) = open(market, asset, amount)?;
            let mut back = 0;
            for _ in 0..kind - 2 {
                if let Ok((next, paid)) = close(&market, &mut position, 1 + part as u16 % 6_000) {
                    market = next;
                    back += paid;
                }
            }
            let (market, paid) = close(&market, &mut position, BPS_DENOMINATOR).ok()?;
            (market, back + paid)
        }
    };
    Some((market, own(back as i64 - amount as i64)))
}

/// Each rebuild moves up to a debt step and an srLP share between the vaults,
/// senior and junior. A share is worth thousands of atoms once enough fees
/// compounded behind it, which whoever launches a market can arrange. A caller that owns the classes it lands on and
/// tries many sizes would collect it again and again: with the payments off,
/// every market below pays such a caller. With them, no single round trip
/// leaves any group of owners ahead, so no number of them does.
#[test]
fn no_round_trip_earns_the_settlement_rounding() {
    let mut rng = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % bound
    };
    let shapes = [
        BTC,
        Shape { vaults: [0, 200], amplification: 10, ..BTC },
        // One vault, a fee that compounds in full, and a doubled index.
        Shape { vaults: [23, 0], compounding_bps: 10_000, index: 3_300_000_000, ..BTC },
        // A whole token worth a thousand dollars, on both sides.
        Shape { decimals: [0, 0], pool: [100_013, 100_007], fee_bps: 1, ..BTC },
        Shape { decimals: [2, 2], pool: [100_137_123, 100_137_077], vaults: [200, 0], ..BTC },
        Shape { decimals: [6, 6], pool: [1_001_371_000_033, 1_001_370_000_077], fee_bps: 0, compounding_bps: 0, ..BTC },
        // Large vaults, with junior taking most of every fee, and little of it.
        Shape { vaults: [4, 4], junior_bps: 9_000, ..BTC },
        Shape { vaults: [2, 2], junior_bps: 1_000, amplification: 10, ..BTC },
        Shape { decimals: [2, 2], pool: [100_137_123, 100_137_077], vaults: [4, 4], junior_bps: 9_000, compounding_bps: 0, ..BTC },
        // An srLP share worth 40, 3,000 and 250,000 atoms of each token.
        Shape { decimals: [6, 6], pool: [1_001_371_033, 1_001_370_077], vaults: [23, 5], grown: 40, ..BTC },
        Shape { decimals: [6, 6], pool: [10_013_713, 10_013_707], vaults: [4, 0], grown: 3_000, fee_bps: 1, compounding_bps: 10_000, ..BTC },
        Shape { decimals: [6, 6], pool: [100_137, 100_139], vaults: [10, 40], grown: 250_000, fee_bps: 1, compounding_bps: 10_000, amplification: 10, ..BTC },
        // Market units no finer than the atoms.
        Shape { decimals: [12, 12], pool: [1_001_371_033, 1_001_370_077], fee_bps: 0, compounding_bps: 0, vaults: [4, 5], ..BTC },
        Shape { decimals: [12, 9], pool: [1_001_371_000_033, 1_001_370_077], vaults: [23, 23], ..BTC },
        Shape { decimals: [9, 12], pool: [17_115_769_600_567, 8_242_311], index: 41_000_000_007, vaults: [0, 5], amplification: 10, fee_bps: 1, ..BTC },
        // Spot far from the price EMA, either way.
        Shape { pushed: Some((Quote, 2)), vaults: [4, 4], ..BTC },
        Shape { pushed: Some((Base, 2)), vaults: [4, 4], ..BTC },
        Shape { decimals: [2, 2], pool: [100_137_123, 100_137_077], pushed: Some((Quote, 3)), vaults: [5, 5], fee_bps: 1, ..BTC },
        Shape { decimals: [2, 2], pool: [100_137_123, 100_137_077], pushed: Some((Base, 3)), vaults: [5, 5], fee_bps: 1, ..BTC },
    ];
    let mut ran = [0_u32; ROUND_TRIPS];
    for (index, shape) in shapes.iter().enumerate() {
        let mut market = build(shape);
        let mark = Mark(current_hlp_curve_prices(&market).unwrap().base_in_quote_e18() as f64 / 1e18);
        let coarse = mark.coarse(&market);
        // A group that owns every class it touches comes out even, to the
        // precision of a sum over the whole pool.
        let pool = mark.pair(&market, market.curve_reserve(Base).unwrap() as f64, market.curve_reserve(Quote).unwrap() as f64);
        let precision = 8.0 * f64::EPSILON * pool;
        assert!(precision < 0.01 * coarse);
        for _ in 0..300 {
            // Most rescues are refused: a vault needs a gap.
            let kind = [0, 1, 2, 3, 4, 5, 5, 6, 6, 7][next(10) as usize];
            let asset = [Base, Quote][next(2) as usize];
            let unit = (coarse / mark.value(&market, asset, 1.0)).max(1.0) as u64;
            let bound = [16, 200, 5_000][next(3) as usize] * unit;
            let amount = 1 + next(bound.min(market.curve_reserve(asset).unwrap() / 4));
            let Some((after, cash)) = round_trip(&market, kind, asset, amount, next(6_000)) else { continue };
            ran[kind as usize] += 1;
            let gain = mark.best_group_gain(&market, &after, mark.pair(&market, cash[0] as f64, cash[1] as f64));
            assert!(gain <= precision, "market {index}: kind {kind} of {amount} {asset:?} earned {} atoms", gain / coarse);
            market = after;
        }
    }
    assert!(ran.iter().all(|count| *count > 100), "{ran:?}");
}

/// An entry pays the vault it joins nothing, because its receipts are priced
/// on the exact value of the holders already there. Read in whole atoms, a
/// small vault's value would lose them up to an atom at each entry.
#[test]
fn an_entry_never_costs_the_holders_it_joins() {
    for (decimals, grown, vaults, index, junior_bps, amplification) in
        [([1_000, 1_000], 3_300_000_000, 9_000, 10), ([200, 200], 1_002_000_000, 5_000, 1), ([23, 23], 1_037_000_000, 5_000, 10), ([4, 4], 1_037_000_000, 1_000, 1)]
        .into_iter()
        // The same with mints whose atoms are the market's own unit, and with
        // srLP shares worth many atoms.
        .flat_map(|shape| [([8, 6], 1, shape), ([12, 12], 1, shape), ([12, 9], 1, shape), ([6, 6], 5_000, shape)])
        .map(|(decimals, grown, shape)| (decimals, grown, shape.0, shape.1, shape.2, shape.3))
    {
        let pool = if grown == 1 { BTC.pool } else { [100_137_123, 100_137_077] };
        let market = ready(&build(&Shape { decimals, pool, grown, vaults, index, junior_bps, amplification, ..BTC }));
        let mark = Mark(current_hlp_curve_prices(&market).unwrap().base_in_quote_e18() as f64 / 1e18);
        for (target, owner) in [(Base, Owner::BaseVault), (Quote, Owner::QuoteVault)] {
            let supply = |market: &Market| if target == Base { market.base_hlp_vault.hlp_supply } else { market.quote_hlp_vault.hlp_supply } as f64;
            let before = mark.holdings(&market, owner);
            let mut amount = 8.0 * market.entry_rounding(target, current_hlp_curve_prices(&market).unwrap()).unwrap().ordinary as f64;
            while amount < market.curve_reserve(target).unwrap() as f64 / 20.0 {
                let (after, _) = enter(&market, target, amount as u64).unwrap();
                let kept = mark.holdings(&after, owner) * supply(&market) / supply(&after);
                assert!(kept - before > -1e-3 * mark.coarse(&market), "{vaults:?} {target:?} {amount}: {} atoms", (kept - before) / mark.coarse(&market));
                amount *= 1.03;
            }
        }
    }
}

/// A rescue is priced before its route runs. If the other vault's last holder
/// leaves on the way, its part goes to senior and no fee is left without an
/// owner.
#[test]
fn a_rescue_pays_senior_for_a_vault_its_route_emptied() {
    let shape = Shape { decimals: [2, 2], pool: [100_137_123, 100_137_077], vaults: [5, 40], ..BTC };
    let fee = LeverageCollateralFee::default();
    let mut market = build(&shape);
    // Trade until rounding leaves the base vault a gap.
    let (quote, settlement) = (1..200)
        .find_map(|amount| {
            market = swap(&market, [Base, Quote][amount as usize % 2], 100 * amount)?.0;
            market.price_hlp_flash_recovery(Base, fee, fee).ok()
        })
        .unwrap();
    assert!(settlement.rounding.quote_vault > 0);
    market.begin_hlp_flash_recovery(quote).unwrap();
    let supply = market.quote_hlp_vault.hlp_supply;
    market.withdraw_single_sided(Quote, supply).unwrap();
    assert_eq!(market.quote_hlp_vault.hlp_supply, 0);
    let left_behind = market.quote_hlp_vault.unallocated_quote_swap_fee_amount;
    let before = fees(&market, Owner::Senior, Quote);
    market.settle_hlp_flash_recovery(quote, settlement, SLOT).unwrap();
    assert_eq!(market.quote_hlp_vault.unallocated_quote_swap_fee_amount, left_behind);
    let owed = settlement.rounding.ordinary + settlement.rounding.quote_vault;
    assert!(fees(&market, Owner::Senior, Quote) - before >= owed as f64 - 1e-3);
    market.assert_market_invariants().unwrap();
}

/// The parts of a unit an entry is priced in must not make the largest amounts
/// a market can hold overflow.
#[test]
fn an_entry_fits_the_largest_amounts_of_far_apart_mints() {
    for (decimals, pool, doublings) in
        [([0, 19], [1 << 38, 1 << 62], 9), ([19, 0], [1 << 62, 1 << 38], 0), ([0, 12], [1 << 58, 1 << 62], 0), ([19, 19], [1 << 62, 1 << 62], 0)]
    {
        let mut market = build(&Shape { decimals, pool, vaults: [0, 0], ..BTC });
        for _ in 0..doublings {
            let reserve = market.curve_reserve(Base).unwrap();
            market = swap(&market, Base, reserve).unwrap().0;
        }
        for target in [Base, Quote, Base, Quote] {
            let amount = market.curve_reserve(target).unwrap() / 40;
            market = enter(&market, target, amount).unwrap().0;
        }
    }
}

/// The payment and the trade's own fee together give every class one debt step
/// and one srLP share of each mint, whatever junior takes of the fee. Sizes run from dust to far
/// above the point where the fee covers everyone alone.
#[test]
fn every_trade_gives_each_class_a_whole_step() {
    for (junior_bps, vaults, fee_bps, compounding_bps, grown) in
        [(1_000, [4, 4], 25, 0), (5_000, [23, 200], 25, 2_500), (9_000, [4, 4], 25, 0), (9_000, [3, 40], 100, 2_500), (5_000, [8, 0], 5, 0)]
        .into_iter()
        .flat_map(|shape| [(1, shape), (50, shape)])
        .map(|(grown, shape)| (shape.0, shape.1, shape.2, shape.3, grown))
    {
        let market = ready(&build(&Shape { junior_bps, vaults, fee_bps, compounding_bps, grown, ..BTC }));
        let prices = current_hlp_curve_prices(&market).unwrap();
        let mut covered = [0, 0];
        for asset in [Base, Quote] {
            let owed = market.settlement_rounding_atoms(asset, prices).unwrap() as f64;
            let mut amount = 8.0 * owed;
            while amount < market.curve_reserve(asset).unwrap() as f64 / 20.0 {
                let mut after = market.clone();
                let mut prepared = prepare(&mut after, asset, amount as u64, SwapCashPolicy::Spot).unwrap();
                covered[usize::from(prepared.quote.settlement_rounding.total() == 0)] += 1;
                prepared.finalize_state(&mut after, SLOT, PROTOCOL_BPS, Default::default()).unwrap();
                for owner in OWNERS {
                    if owner == Owner::QuoteVault && vaults[1] == 0 {
                        continue;
                    }
                    let given = fees(&after, owner, asset) - fees(&market, owner, asset);
                    assert!(given > owed - 1e-3, "junior {junior_bps}, {vaults:?}: {amount} {asset:?} gave {owner:?} {given} of {owed}");
                }
                amount *= 1.07;
            }
        }
        assert!(covered.iter().all(|count| *count > 20), "{covered:?}");
    }
}

/// An ordinary trade's own fee covers every class, so it pays nothing. A dust
/// trade pays each class, on top of what it trades, and every atom stays
/// backed: ordinary LPs earn theirs at once and a vault's waits with its other
/// fees of the slot.
#[test]
fn only_dust_trades_pay_settlement_rounding_and_each_class_receives_it() {
    let start = build(&BTC);
    let mut market = start.clone();
    let ordinary = prepare(&mut market, Quote, 5_000_000_000, SwapCashPolicy::Spot).unwrap().quote;
    assert_eq!(ordinary.settlement_rounding, SettlementRounding::default());
    assert_eq!(ordinary.amount_in(), 5_000_000_000);

    let mut market = start.clone();
    // Twenty cents.
    let amount = 200_000;
    let before = market.quote_side.clone();
    let mut prepared = prepare(&mut market, Quote, amount, SwapCashPolicy::Spot).unwrap();
    let quote = prepared.quote;
    let paid = quote.settlement_rounding;
    // An atom of the base is a thousand quote atoms. A class is owed one, an
    // atom of the quote, and an srLP share, which claims 32 of each.
    let whole = start.settlement_rounding_atoms(Quote, current_hlp_curve_prices(&start).unwrap()).unwrap();
    assert_eq!(whole, 1_065);
    assert!(paid.ordinary > 0 && paid.ordinary <= whole && paid.base_vault <= whole && paid.quote_vault <= whole, "{paid:?}");
    assert!(paid.junior > 0 && paid.junior <= whole, "{paid:?}");
    assert!(paid.base_vault > paid.ordinary && paid.quote_vault > paid.base_vault, "{paid:?}");
    assert_eq!(quote.fee.reserve_credit + paid.total(), amount);
    prepared.finalize_state(&mut market, SLOT, PROTOCOL_BPS, Default::default()).unwrap();
    let side = &market.quote_side;
    let fees = side.fees.swap_fee_custody_balance - before.fees.swap_fee_custody_balance;
    assert_eq!(side.reserves.cash_reserve - before.reserves.cash_reserve + fees, amount);
    assert!(fees >= paid.total());
    side.fees.assert_backed().unwrap();
    assert!(market.base_hlp_vault.unallocated_quote_swap_fee_amount >= paid.base_vault);
    assert!(market.quote_hlp_vault.unallocated_quote_swap_fee_amount >= paid.quote_vault);
    // The next slot hands the vaults' part to their holders.
    let index = market.base_hlp_vault.quote_swap_fee_growth_index_q64;
    market.last_update_slot = SLOT + 1;
    market.checkpoint_hlp_vaults().unwrap();
    assert_eq!(market.base_hlp_vault.unallocated_quote_swap_fee_amount, 0);
    assert!(market.base_hlp_vault.quote_swap_fee_growth_index_q64 > index);

    // No live vault, nothing to round: even one atom trades whole.
    let mut plain = build(&Shape { vaults: [0, 0], fee_bps: 0, compounding_bps: 0, ..BTC });
    let quote = prepare(&mut plain, Base, 1, SwapCashPolicy::Spot).unwrap().quote;
    assert_eq!(quote.settlement_rounding, SettlementRounding::default());
}

/// No position is too small to leave. Opening pays for the close to come, so a
/// full close pays nothing, even on collateral a partial close cannot cover the
/// payment with; a liquidation pays nothing either.
#[test]
fn a_full_close_and_a_liquidation_never_pay_settlement_rounding() {
    let mut start = build(&BTC);
    // Fifty dollars of margin: a hundred thousand units of base collateral.
    let (market, position) = open(&start, Quote, 50_000_000).unwrap();
    // Any size of a position that repaid its debt.
    let policy = |full| SwapCashPolicy::Close {
        debt_asset: Quote,
        debt_shares: 0,
        debt_principal: 0,
        shares_to_burn: 0,
        full,
    };
    for amount in [2, 3, 6, position.collateral_amount] {
        let quote = prepare(&mut market.clone(), Base, amount, policy(true)).unwrap().quote;
        assert_eq!(quote.settlement_rounding, SettlementRounding::default(), "{amount}");
        let quote = prepare(&mut start, Base, amount, SwapCashPolicy::LiquidationQuote).unwrap().quote;
        assert_eq!(quote.settlement_rounding, SettlementRounding::default(), "{amount}");
    }
    let error = prepare(&mut market.clone(), Base, 3, policy(false)).unwrap_err();
    assert_eq!(error, error!(ErrorCode::InsufficientOutputAmount));
    // The position closes whole and pays out.
    let mut position = position;
    let (_, paid) = close(&market, &mut position, BPS_DENOMINATOR).unwrap();
    assert!(paid > 49_000_000, "{paid}");

    // An opening pays twice what a swap of the same size does.
    let borrow = SwapCashPolicy::Borrow { asset: Quote, amount: 1 };
    let pays = |policy| {
        let quote = prepare(&mut build(&Shape { fee_bps: 0, compounding_bps: 0, ..BTC }), Quote, 100_000, policy).unwrap().quote;
        quote.settlement_rounding.total()
    };
    assert_eq!(pays(borrow), 2 * pays(SwapCashPolicy::Spot));
}
