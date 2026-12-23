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
};

fn build(shape: &Shape) -> Market {
    let mut market = Market::current_layout();
    [market.base_side.asset_decimals, market.quote_side.asset_decimals] = shape.decimals;
    market.debt.base_borrow_index_nad = shape.index;
    market.debt.quote_borrow_index_nad = shape.index;
    market.add_liquidity(shape.pool[0], shape.pool[1]).unwrap();
    market.finalize_amm_transition_and_observe_risk(1).unwrap();
    for (target, pool, part) in [(Base, shape.pool[0], shape.vaults[0]), (Quote, shape.pool[1], shape.vaults[1])] {
        if part > 0 {
            market.deposit_single_sided(target, pool / part, 1).unwrap();
            market.finalize_amm_transition_and_observe_risk(1).unwrap();
        }
    }
    market.config.swap_fee_bps = shape.fee_bps;
    market.config.amm = AmmConfig { compounding_fee_bps: shape.compounding_bps, ..AmmConfig::default() };
    if shape.amplification > 1 {
        market.config.amm.peak_amplification_nad = shape.amplification * NAD;
        market.config.amm.core_half_width_bps = 150;
        market.config.amm.fade_width_bps = 475;
    }
    market.checkpoint_amm_neutral_inventory_raw(1, None).unwrap();
    ready(&market)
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

/// Who owns what, at one fixed price and without flooring to atoms.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Owner {
    BaseVault,
    QuoteVault,
    Ordinary,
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
        const Q64: f64 = 18_446_744_073_709_551_616.0;
        let fees = |vault: &HlpVault| {
            let earned = |index: u128, waiting: u64| index as f64 / Q64 * vault.hlp_supply as f64 + waiting as f64;
            self.pair(
                market,
                earned(vault.base_swap_fee_growth_index_q64, vault.unallocated_base_swap_fee_amount),
                earned(vault.quote_swap_fee_growth_index_q64, vault.unallocated_quote_swap_fee_amount),
            )
        };
        match owner {
            Owner::BaseVault => self.vault(market, Base) + fees(&market.base_hlp_vault),
            Owner::QuoteVault => self.vault(market, Quote) + fees(&market.quote_hlp_vault),
            Owner::Ordinary => {
                let backed = |asset| market.curve_reserve(asset).unwrap() as f64 - market.hlp_live_reserve(asset).unwrap() as f64;
                let shares = (market.yield_eligible_srlp_supply().unwrap()
                    - market.base_hlp_vault.srlp_shares
                    - market.quote_hlp_vault.srlp_shares) as f64;
                let earned = |side: &MarketSide| side.fees.swap_fee_growth_index_q64 as f64 / Q64 * shares;
                self.pair(market, backed(Base), backed(Quote)) - self.vault(market, Base) - self.vault(market, Quote)
                    + self.pair(market, earned(&market.base_side), earned(&market.quote_side))
            }
        }
    }
}

/// Everything a caller can do that rebuilds the vaults and hands its tokens
/// back: enter and leave, trade there and back, open and close in one part or
/// several. Returns the market and the caller's cash, in the asset it used.
fn round_trip(market: &Market, kind: u64, asset: MarketAsset, amount: u64, part: u64) -> Option<(Market, i64)> {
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
    Some((market, back as i64 - amount as i64))
}

/// Each rebuild moves up to about an atom of the coarser token between
/// ordinary LPs and the vaults. A caller that owns the class it lands on and
/// tries many sizes would collect it again and again: with the payments off,
/// every market below pays such a caller. With them, no single round trip
/// leaves any owner ahead, so no number of them does.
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
    ];
    let mut ran = [0_u32; 5];
    for (index, shape) in shapes.iter().enumerate() {
        let mut market = build(shape);
        let mark = Mark(current_hlp_curve_prices(&market).unwrap().base_in_quote_e18() as f64 / 1e18);
        let coarse = mark.coarse(&market);
        for _ in 0..240 {
            let kind = next(5);
            let asset = [Base, Quote][next(2) as usize];
            let unit = (coarse / mark.value(&market, asset, 1.0)).max(1.0) as u64;
            let bound = [16, 200, 5_000][next(3) as usize] * unit;
            let amount = 1 + next(bound.min(market.curve_reserve(asset).unwrap() / 4));
            let Some((after, cash)) = round_trip(&market, kind, asset, amount, next(6_000)) else { continue };
            ran[kind as usize] += 1;
            for owner in [Owner::BaseVault, Owner::QuoteVault, Owner::Ordinary] {
                let gain = mark.holdings(&after, owner) - mark.holdings(&market, owner)
                    + mark.value(&market, asset, cash as f64);
                assert!(gain <= 0.0, "market {index}, {owner:?}: kind {kind} of {amount} {asset:?} earned {} atoms", gain / coarse);
            }
            market = after;
        }
    }
    assert!(ran.iter().all(|count| *count > 100), "{ran:?}");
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
    // An atom of the base is a thousand quote atoms, and one more of the quote.
    assert!(paid.ordinary > 0 && paid.ordinary <= 1_001 && paid.base_vault <= 1_001 && paid.quote_vault <= 1_001, "{paid:?}");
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
