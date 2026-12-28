use super::super::*;
use super::{exposure, grow, guide, lend, pool, public_debt, rebuilt, Vectors, ASSETS};
use crate::{
    state::{BorrowPosition, LeverageMarginTerms, LeveragePosition, ProtocolAuctionSplit},
    transitions::{
        amm::{FinalizedSwapState, PreparedSwap, SwapRequest},
        flash_liquidation::LiquidationPositionRef,
        flash_settlement::LiquidationPositionMut,
        leverage_debt_from_margin,
        liquidity::SwapCashPolicy,
        AmmSwapQuote, LeverageCollateralFee, LeverageSwapFeeCredit,
    },
};
use rand::Rng;

const PROTOCOL_FEE_BPS: u16 = 1_000;

// Three generated markets immediately before emergency quote preparation.
// The first needs the original spot even though the point remains covered.
// The others require a newly underwater survivor to freeze before rebuilding.
#[test]
fn inventory_losses_use_the_prepared_mark_and_freeze_only_negative_equity() {
    use crate::state::{OracleObservation, RuntimePricing};
    for (bytes, mask, shrinks) in [
        (include_bytes!("../fixtures/inventory-mark.bin").as_slice(), 0, false),
        (
            include_bytes!("../fixtures/inventory-freeze-quote.bin").as_slice(),
            2,
            false,
        ),
        (
            include_bytes!("../fixtures/inventory-freeze-base.bin").as_slice(),
            1,
            true,
        ),
    ] {
        let mut data = bytes;
        let mut market = <Market as AnchorDeserialize>::deserialize(&mut data).unwrap();
        let (slot, report, side, leverage) = <(u64, u128, u8, bool)>::deserialize(&mut data).unwrap();
        if report != 0 {
            market.oracle.runtime = RuntimePricing::bind(
                market.oracle.policy,
                OracleObservation {
                    price_e18: report,
                    ..Default::default()
                },
            );
        }
        let asset = MarketAsset::try_from_code(side).unwrap();
        let mut position = if leverage {
            Position::Leverage(LeveragePosition::deserialize(&mut data).unwrap())
        } else {
            Position::Borrow(BorrowPosition::deserialize(&mut data).unwrap(), asset)
        };
        assert!(data.is_empty());
        market.assert_market_invariants().unwrap();
        assert_eq!(market.amm.frozen_hlp_mask, 0);
        // The clock and any due controller step precede the inventory sale.
        // Compute this boundary separately so a change during quote preparation
        // cannot silently become the expected price.
        let mut reference = market.clone();
        reference.prepare_amm_for_swap(slot).unwrap();
        reference.advance_one_amm_controller_target(slot).unwrap();
        let price = reference.current_concentrated_spot_prices_e18().unwrap().unwrap();
        let start = reference.ordinary_curve_point_nad().unwrap();
        let center = reference.amm.center_price_e18;
        let expected = match mask {
            0 => (3360000000000, 1253711525765737990901),
            2 => (32738127310098114, 18936311376),
            _ => (69937813790578006749180563, 1037144649137934),
        };
        assert_eq!((start.base_reserve, start.quote_reserve), expected);
        let deficits = ASSETS.map(|a| market.side(a).fees.ledger.deficit);
        let fee = LeverageCollateralFee::default();
        let open = position.as_ref();
        let mut prepared = market
            .prepare_emergency_liquidation(
                &open,
                asset,
                open.collateral(asset),
                true,
                fee,
                fee,
                fee,
                0,
                slot,
                PROTOCOL_FEE_BPS,
            )
            .unwrap();
        assert_eq!(market.ordinary_curve_point_nad().unwrap(), start);
        assert_eq!(market.amm.frozen_hlp_mask, 0);
        let result = market
            .apply_emergency_liquidation(
                &mut position.as_mut(),
                asset,
                &mut prepared,
                slot,
                PROTOCOL_FEE_BPS,
                ProtocolAuctionSplit::default(),
            )
            .unwrap();
        let settled = result.0.unwrap().lifecycle;
        assert!(settled.socialized_principal_loss > 0 || settled.interest_written_off > 0);
        assert_eq!(position.as_ref().shares(asset), 0);
        assert_eq!(position.as_ref().collateral(asset), 0);
        market.assert_market_invariants().unwrap();
        assert_eq!(ASSETS.map(|a| market.side(a).fees.ledger.deficit), deficits);
        assert_eq!(market.amm.frozen_hlp_mask, mask);
        let point = market.ordinary_curve_point_nad().unwrap();
        let inventory = market.ordinary_inventory_point_nad().unwrap();
        assert_eq!(point, start.within_inventory(inventory).unwrap());
        assert_eq!(point != start, shrinks);
        assert!(point.base_reserve <= start.base_reserve && point.quote_reserve <= start.quote_reserve);
        assert_eq!(market.amm.center_price_e18, center);
        let end = market.current_concentrated_spot_prices_e18().unwrap().unwrap();
        assert_eq!((end.base_e18, end.quote_e18), (price.base_e18, price.quote_e18));
    }
}

/// `cargo test -p dusk --lib formal::positions -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn positions() {
    let mut v = Vectors::new("positions");
    for _ in 0..500 * v.scale {
        life(&mut v);
    }
}

/// A leveraged position, or a loan against collateral outside the pool.
#[derive(Clone)]
pub(super) enum Position {
    Leverage(LeveragePosition),
    Borrow(BorrowPosition, MarketAsset),
}

impl Position {
    pub(super) fn new(isolated: bool, asset: MarketAsset, (shares, principal): (u128, u64), collateral: u64) -> Self {
        if isolated {
            let empty = [0; LeveragePosition::INIT_SPACE];
            let mut position = LeveragePosition::deserialize(&mut &empty[..]).unwrap();
            position.debt_asset = asset.code();
            (position.debt_shares, position.debt_principal) = (shares, principal.into());
            position.collateral_amount = collateral;
            position.margin_terms = LeverageMarginTerms::at_entry(collateral).unwrap();
            return Self::Leverage(position);
        }
        let mut position = BorrowPosition::default();
        let i = asset.code() as usize;
        (position.principal_basis[i], position.share_basis[i]) = (principal, shares);
        match asset {
            MarketAsset::Base => {
                (position.fixed_base_shares, position.fixed_base_principal) = (shares, principal);
                position.quote_collateral = collateral;
            }
            MarketAsset::Quote => {
                (position.fixed_quote_shares, position.fixed_quote_principal) = (shares, principal);
                position.base_collateral = collateral;
            }
        }
        Self::Borrow(position, asset)
    }

    pub(super) fn as_ref(&self) -> LiquidationPositionRef<'_> {
        match self {
            Self::Leverage(position) => LiquidationPositionRef::Leverage(position),
            Self::Borrow(position, _) => LiquidationPositionRef::Borrow(position),
        }
    }

    pub(super) fn as_mut(&mut self) -> LiquidationPositionMut<'_> {
        match self {
            Self::Leverage(position) => LiquidationPositionMut::Leverage(position),
            Self::Borrow(position, _) => LiquidationPositionMut::Borrow(position),
        }
    }

    fn debt_asset(&self) -> MarketAsset {
        match self {
            Self::Leverage(position) => position.debt_asset().unwrap(),
            Self::Borrow(_, asset) => *asset,
        }
    }
}

/// One pool, and the positions opened, reduced, closed and liquidated in it.
fn life(v: &mut Vectors) {
    let Some((mut market, _, atoms)) = pool(v) else { return };
    market.protocol_interest_markup_bps = v.pick(&[0, 1_000, 10_000]);
    market.config.divergence_fee_share_cap_bps = 2_000;
    let amm = &mut market.config.amm;
    // The one-token fee setting is gone: fees are always in the input token.
    amm.divergence_fee_coefficient_nad = v.pick(&[0, 10 * NAD]);
    // With a center that moves, surcharges are kept back for its next move.
    amm.adjustment_step_nad = if amm.is_cpmm() {
        0
    } else {
        v.pick(&[NAD / 1_000_000, NAD / 1_000])
    };
    let lambda = v.pick(&[0, 0, 0, 1, 3_000, 9_000]);
    let (mut slot, mut held) = (1, Vec::new());
    for step in 0..16 {
        slot += v.pick(&[0, 0, 1, 1_000]);
        // A report near the pool's own price.
        if lambda > 0 && (step == 0 || v.rng.gen_ratio(1, 4)) {
            let Ok(Some(spot)) = market.current_concentrated_spot_price_e18() else {
                return;
            };
            let price = v.near(spot, 0.05).max(1);
            guide(&mut market, lambda, price);
        }
        let (mut next, mut after) = (market.clone(), held.clone());
        if act(v, &mut next, &mut after, atoms, slot).is_some() {
            (market, held) = (next, after);
        }
    }
}

fn act(v: &mut Vectors, market: &mut Market, held: &mut Vec<Position>, atoms: [u64; 2], slot: u64) -> Option<()> {
    if v.rng.gen_ratio(1, 3) {
        grow(v, market)?;
    }
    market.accrue_interest_to_slot(slot).ok()?;
    // As much set aside for the center as fits.
    if v.rng.gen_ratio(1, 4) {
        let reserves = &mut market.side_mut(v.pick(&ASSETS)).reserves;
        reserves.protected_recenter_reserve = v.near(reserves.live_reserve, 0.01) as u64;
    }
    rebuilt(v, market);
    let asset = v.pick(&ASSETS);
    let own = atoms[asset.code() as usize];
    let part = u128::from(own / v.pick(&[10, 100, 1_000]));
    let amount = v.near(part, 1.0) as u64 + 1;
    match v.rng.gen_range(0..8) {
        0 => {
            let mut swap = request(slot, asset, amount).prepare(market).ok()?;
            record(v, market, &swap.clone(), SwapCashPolicy::Spot, |market| {
                swap.finalize_state(market, slot, PROTOCOL_FEE_BPS, ProtocolAuctionSplit::default())
            })?;
        }
        1 | 2 => {
            let margin = amount;
            let amount = leverage_debt_from_margin(margin, v.pick(&[11_000, 20_000, 50_000])).ok()?;
            let policy = SwapCashPolicy::Borrow { asset, amount };
            let mut swap = request(slot, asset, margin + amount)
                .prepare_with_cash_policy(market, policy)
                .ok()?;
            let shares = trade(v, market, &mut swap, policy, slot)?.lifecycle.added_debt_shares;
            held.push(Position::new(true, asset, (shares, amount), swap.quote.amount_out));
        }
        3 => {
            let debt = lend(market, asset, amount, false)?;
            let other = u128::from(atoms[asset.opposite().code() as usize]);
            let worth = other * u128::from(debt.1) / u128::from(own);
            held.push(Position::new(false, asset, debt, v.near(worth, 1.0) as u64 + 4));
        }
        choice => {
            let mut position = held.swap_remove(v.rng.gen_range(0..held.len().max(1)).min(held.len().checked_sub(1)?));
            let left = match &mut position {
                Position::Leverage(open) if choice == 4 => decrease(v, market, open, slot)?,
                Position::Leverage(open) if choice == 5 => close(v, market, open, slot)?,
                _ if choice == 6 => sell(v, market, &mut position, slot)?,
                _ => write_off(v, market, &mut position, slot)?,
            };
            if left {
                held.push(position);
            }
        }
    }
    for asset in ASSETS {
        let backing = held.iter().filter(|position| matches!(position, Position::Leverage(_)));
        let backing = backing.filter(|position| position.debt_asset() == asset.opposite());
        *exposure(market, asset) = backing
            .map(|position| position.as_ref().collateral(asset.opposite()))
            .sum();
    }
    Some(())
}

fn request(slot: u64, asset_in: MarketAsset, reserve_credit: u64) -> SwapRequest {
    SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit,
        protocol_fee_bps: PROTOCOL_FEE_BPS,
    }
}

/// Sells part of the collateral to repay debt. True if the position stays open.
fn decrease(v: &mut Vectors, market: &mut Market, position: &mut LeveragePosition, slot: u64) -> Option<bool> {
    let debt_asset = position.debt_asset().unwrap();
    let policy = SwapCashPolicy::Decrease {
        debt_asset,
        debt_shares: position.debt_shares,
        debt_principal: position.debt_principal,
    };
    let sold = position.collateral_amount / v.pick(&[2, 3, 10, 1_000]);
    let mut swap = request(slot, debt_asset.opposite(), sold)
        .prepare_with_cash_policy(market, policy)
        .ok()?;
    let left = trade(v, market, &mut swap, policy, slot)?.lifecycle;
    (position.debt_shares, position.debt_principal) = (left.position_debt_shares, left.position_debt_principal);
    position.collateral_amount -= sold;
    Some(position.debt_shares > 0)
}

/// Closes all of a position or a part.
fn close(v: &mut Vectors, market: &mut Market, position: &mut LeveragePosition, slot: u64) -> Option<bool> {
    let debt_asset = position.debt_asset().unwrap();
    let close_bps = v.pick(&[10_000, 10_000, 5_000, 1]);
    let slice = market.leverage_close_slice(position, close_bps).ok()?;
    let policy = SwapCashPolicy::Close {
        debt_asset,
        debt_shares: position.debt_shares,
        debt_principal: position.debt_principal,
        shares_to_burn: slice.debt_shares,
        // As `close_leverage` sets it: a full close pays no settlement rounding.
        full: close_bps == 10_000,
    };
    let request = request(slot, debt_asset.opposite(), slice.collateral_amount);
    let mut swap = request.prepare_with_cash_policy(market, policy).ok()?;
    let left = trade(v, market, &mut swap, policy, slot)?.lifecycle;
    (position.debt_shares, position.debt_principal) = (left.position_debt_shares, left.position_debt_principal);
    position.collateral_amount -= slice.collateral_amount;
    Some(position.debt_shares > 0)
}

/// Liquidates through the curve, as the paired settlement of a flash liquidation does.
fn sell(v: &mut Vectors, market: &mut Market, position: &mut Position, slot: u64) -> Option<bool> {
    let asset = position.debt_asset();
    let (shares, collateral) = (position.as_ref().shares(asset), position.as_ref().collateral(asset));
    let full = shares < 2 || v.rng.gen();
    let part = v.near(shares / 2, 1.0).clamp(1, shares.max(2) - 1);
    let (burned, sold) = if full {
        (shares, collateral)
    } else {
        (part, collateral / 2)
    };
    let allocation = market
        .liquidation_debt_allocation(&position.as_ref(), asset, burned)
        .ok()?;
    let quote_only = SwapCashPolicy::LiquidationQuote;
    let mut swap = request(slot, asset.opposite(), sold)
        .prepare_with_cash_policy(market, quote_only)
        .ok()?;
    let paid = allocation.debt.min(swap.quote.amount_out);
    let repayment = if full {
        v.pick(&[paid, paid, paid / 2])
    } else {
        allocation.debt
    };
    let policy = SwapCashPolicy::SettleLiquidation {
        debt_asset: asset,
        isolated: matches!(position, Position::Leverage(_)),
        full,
        shares: burned,
        principal_removed: allocation.principal,
        debt_reduced: allocation.debt,
        repayment,
        junior_loss_cap: None,
    };
    swap.bind_liquidation(market, policy).ok()?;
    trade(v, market, &mut swap, policy, slot)?;
    // The repaid principal only fed the removed daily borrow limit.
    market
        .apply_liquidation_position(&mut position.as_mut(), asset, allocation, sold, full)
        .unwrap();
    Some(!full)
}

/// Settles an insolvent position at the average price, whole.
fn write_off(v: &mut Vectors, market: &mut Market, position: &mut Position, slot: u64) -> Option<bool> {
    let asset = position.debt_asset();
    let collateral = position.as_ref().collateral(asset);
    let owed = Debt::shares_to_debt(position.as_ref().shares(asset), market.debt.borrow_index(asset)).ok()?;
    // An average at which the collateral is worth about the debt, or less.
    let risk = market.current_risk_at_slot(slot).ok()?;
    let worth = u128::from(market.liquidation_value_at(asset, collateral, &risk).ok()?);
    let price = match asset {
        MarketAsset::Base => risk.quote_price_ema_e18,
        MarketAsset::Quote => risk.base_price_ema_e18,
    };
    let price = v.near(mul_div_u128(price, owed * 2, worth * 3).ok()?, 0.5).max(1);
    let inverse = Price::invert(price, Rounding::Down).ok()?;
    (market.risk.base_price_ema_e18, market.risk.quote_price_ema_e18) = match asset {
        MarketAsset::Base => (inverse, price),
        MarketAsset::Quote => (price, inverse),
    };
    let fee = LeverageCollateralFee::default();
    let open = position.as_ref();
    let mut prepared = market
        .prepare_emergency_liquidation(&open, asset, collateral, true, fee, fee, fee, 0, slot, PROTOCOL_FEE_BPS)
        .ok()?;
    let swap = *prepared.swap.clone()?;
    let policy = prepared.policy;
    record(v, market, &swap, policy, |market| {
        let split = ProtocolAuctionSplit::default();
        let settled = market.apply_emergency_liquidation(
            &mut position.as_mut(),
            asset,
            &mut prepared,
            slot,
            PROTOCOL_FEE_BPS,
            split,
        )?;
        Ok(settled.0.unwrap())
    })?;
    Some(false)
}

/// Applies a prepared trade as its instruction does, and records it.
fn trade(
    v: &mut Vectors,
    market: &mut Market,
    swap: &mut PreparedSwap,
    policy: SwapCashPolicy,
    slot: u64,
) -> Option<FinalizedSwapState> {
    let prepared = swap.clone();
    let fee = swap.quote.fee.claimable_fee_debit;
    let fee = LeverageSwapFeeCredit::from_total_actual_credit(&swap.leverage_quote(), fee).unwrap();
    let split = ProtocolAuctionSplit::default();
    record(v, market, &prepared, policy, |market| {
        swap.apply(market, policy, fee, slot, PROTOCOL_FEE_BPS, split, None)
    })
}

/// What a trade does to both reserves, their debts and the interest ledgers. Its quote, the settlement rounding
/// it pays, the interest the vaults pay, the debts they end with and what their rebuilds leave over are inputs.
///
/// A line is `position_trade` and then, in this order:
/// * the policy (`numbers`): its code and six numbers;
/// * for the token paid in and then the token paid out: its borrow index and `side`;
/// * the interest markup, the surcharge the token paid in has locked up already, the quote's input that reaches
///   the curve, its output, its curve output, 1 if its fees are in the token paid in (always, now), the surcharge
///   it retains and its claimable fee;
/// * the settlement rounding the trade pays (`AmmSwapQuote::settlement_rounding`), in atoms of the token paid in:
///   to the vault whose target is the token paid in, then to the vault whose target is the token paid out;
/// * for the token paid in and then the token paid out: the funding interest the vault borrowing it pays, the
///   reserve its debt funds afterwards, and the leftover of the vault whose target it is: what the trade's
///   rebuilds credit to that vault's holders, in atoms of the token;
/// * 1 if those leftovers were measured (below), 0 if they are the plan's (`base_leftover` / `quote_leftover`).
///
/// A refused trade never got to its hedges: the planned ones stand in. A trade that writes off debt, or settles
/// inventory, rebuilds the vaults again from a plan made after the write-off, out of reach here. Its leftovers are
/// then measured where they end up, in the interest published to each vault's holders (`leftovers`). Every other
/// trade checks that measurement against its plan.
///
/// The outputs are `side` of both tokens afterwards, the surcharge locked up, the debt written off, the
/// protocol's part of it, and what the fee custody of the token paid in gained.
fn record(
    v: &mut Vectors,
    market: &mut Market,
    swap: &PreparedSwap,
    policy: SwapCashPolicy,
    apply: impl FnOnce(&mut Market) -> Result<FinalizedSwapState>,
) -> Option<FinalizedSwapState> {
    let (quote, plan) = (swap.quote, swap.concentrated_transition.clone().unwrap());
    let inventory = swap.inventory_settlement.is_some();
    let before = market.clone();
    // Keep the original settlement error for the vector and its diagnostic.
    let (applied, snapshot) = crate::transitions::amm::loss_inputs::capture(|| apply(market));
    let state = applied.as_ref().ok().copied();
    let after = &*market;
    let assets = [quote.asset_in, quote.asset_in.opposite()];
    let fee_asset = MarketAsset::try_from_code(quote.fee.fee_asset).unwrap();
    let bucket = |market: &Market| u128::from(market.side(fee_asset).reserves.protected_recenter_reserve);
    let custody = |market: &Market| market.side(fee_asset).fees.swap_fee_custody_balance;
    // What the trade pays the vault whose target is `asset`.
    let rounding = |asset: MarketAsset| match asset {
        MarketAsset::Base => quote.settlement_rounding.base_vault,
        MarketAsset::Quote => quote.settlement_rounding.quote_vault,
    };
    let fresh = state.is_some_and(|state| {
        let lifecycle = state.lifecycle;
        inventory || lifecycle.socialized_principal_loss > 0 || lifecycle.interest_written_off > 0
    });
    let measured = state.map(|_| leftovers(&before, after, policy, &quote));
    // Compare the actual Q64 entitlement change to both pieces of the
    // cash ledger. A later rematch can credit a second whole remainder.
    let extra = snapshot.installed_credits;
    let expected = (plan.base_leftover + extra[0], plan.quote_leftover + extra[1]);
    if !fresh {
        if let Some(measured) = measured {
            assert_eq!(
                measured,
                expected,
                "leftovers measured off the plan's"
            );
        }
    }
    let measured = measured.filter(|_| fresh);

    let mut input = numbers(policy);
    for asset in assets {
        input.push(before.debt.borrow_index(asset));
        input.extend(side(&before, asset));
    }
    input.extend([
        before.protocol_interest_markup_bps.into(),
        bucket(&before),
        quote.fee.amount_in_for_quote.into(),
        quote.amount_out.into(),
        quote.gross_amount_out.into(),
        u128::from(fee_asset == quote.asset_in),
        quote.fee.retained_surcharge.into(),
        quote.fee.claimable_fee_debit.into(),
    ]);
    input.extend(assets.map(|asset| u128::from(rounding(asset))));
    for asset in assets {
        let (paid, leg) = match (state, asset) {
            (Some(state), MarketAsset::Base) => (
                state.quote_rebalance.interest_paid,
                after.hlp_live_reserve(asset).unwrap(),
            ),
            (Some(state), MarketAsset::Quote) => (
                state.base_rebalance.interest_paid,
                after.hlp_live_reserve(asset).unwrap(),
            ),
            (None, MarketAsset::Base) => (plan.quote_interest_paid, plan.final_quote_hlp_live.into()),
            (None, MarketAsset::Quote) => (plan.base_interest_paid, plan.final_base_hlp_live.into()),
        };
        let left = match (asset, measured) {
            (MarketAsset::Base, Some((base, _))) => base,
            (MarketAsset::Quote, Some((_, quote))) => quote,
            (MarketAsset::Base, None) => expected.0,
            (MarketAsset::Quote, None) => expected.1,
        };
        input.extend([paid.into(), leg, left.into()]);
    }
    input.push(fresh.into());
    input.extend(snapshot.inventory);
    input.extend(snapshot.book);
    v.line("position_trade", &input, || {
        let lifecycle = applied?.lifecycle;
        let lost = u128::from(lifecycle.socialized_principal_loss) + u128::from(lifecycle.interest_written_off);
        let mut out = assets.map(|asset| side(after, asset)).concat();
        out.extend([
            bucket(after) - bucket(&before),
            lost,
            lifecycle.protocol_written_off.into(),
            (custody(after) - custody(&before)).into(),
        ]);
        Ok(out.iter().map(u128::to_string).collect())
    });
    state
}

/// The leftovers a trade from `before` to `after` credited to the holders of the base vault and of the quote
/// vault, in atoms of each one's target. A vault's holders are paid interest in its target only by its rebuilds'
/// leftovers (`hold_hlp_leftover`) and by public interest the trade credits (`credit_interest`), which only its
/// debt step does (`apply_leverage_lifecycle_transition`). So the leftovers are what the vault published in all,
/// less what the debt step alone publishes, replayed on a copy of `before`.
fn leftovers(before: &Market, after: &Market, policy: SwapCashPolicy, quote: &AmmSwapQuote) -> (u64, u64) {
    let mut debt_step = before.clone();
    if policy != SwapCashPolicy::Spot {
        debt_step
            .apply_leverage_lifecycle_transition(
                policy,
                quote.asset_in,
                quote.fee.amount_in_for_quote,
                quote.amount_out,
                quote.gross_amount_out,
            )
            .unwrap();
    }
    let left = |target| {
        let left = published(before, after, target) - published(before, &debt_step, target);
        u64::try_from(left).unwrap()
    };
    (left(MarketAsset::Base), left(MarketAsset::Quote))
}

/// Interest in its target published to the holders of the vault whose target is `target`, from `from` to `to`:
/// what its growth index took in, with the carry below a unit, and what waits unallocated. A trade mints and burns
/// no receipts, so the supply the index divides by stays the same.
fn published(from: &Market, to: &Market, target: MarketAsset) -> i128 {
    let vault = |market: &Market| {
        let vault = match target {
            MarketAsset::Base => &market.base_hlp_vault,
            MarketAsset::Quote => &market.quote_hlp_vault,
        };
        let (index, carry, waiting) = match target {
            MarketAsset::Base => (
                vault.base_interest_growth_index_q64,
                vault.base_interest_growth_remainder_scaled,
                vault.unallocated_base_interest_amount,
            ),
            MarketAsset::Quote => (
                vault.quote_interest_growth_index_q64,
                vault.quote_interest_growth_remainder_scaled,
                vault.unallocated_quote_interest_amount,
            ),
        };
        (vault.hlp_supply, index, carry, waiting)
    };
    let ((supply, index, carry, waiting), (supply_to, index_to, carry_to, waiting_to)) = (vault(from), vault(to));
    assert_eq!(supply, supply_to);
    // Each unit allocated adds `2^64` to `index * supply + carry` (`distribute_growth_q64`).
    let scaled = (index_to - index) * u128::from(supply) + u128::from(carry_to) - u128::from(carry);
    assert_eq!(scaled % (1 << 64), 0);
    i128::from(waiting_to) - i128::from(waiting) + (scaled >> 64) as i128
}

/// A policy as `Leverage.Policy` counts them. A close also says whether it closes the whole position, which pays
/// no settlement rounding.
fn numbers(policy: SwapCashPolicy) -> Vec<u128> {
    let [code, rest] = match policy {
        SwapCashPolicy::Spot => [vec![0], vec![]],
        SwapCashPolicy::Borrow { amount, .. } => [vec![1], vec![amount.into()]],
        SwapCashPolicy::Decrease {
            debt_shares,
            debt_principal,
            ..
        } => [vec![2], vec![debt_shares, debt_principal]],
        SwapCashPolicy::Close {
            debt_shares,
            debt_principal,
            shares_to_burn,
            full,
            ..
        } => [vec![3], vec![debt_shares, debt_principal, shares_to_burn, full.into()]],
        SwapCashPolicy::SettleLiquidation {
            isolated,
            full,
            shares,
            principal_removed,
            debt_reduced,
            repayment,
            ..
        } => [
            vec![5],
            vec![
                isolated.into(),
                full.into(),
                shares,
                principal_removed.into(),
                debt_reduced.into(),
                repayment.into(),
            ],
        ],
        SwapCashPolicy::Liquidate { .. } | SwapCashPolicy::LiquidationQuote => unreachable!(),
    };
    let mut numbers = [code, rest].concat();
    numbers.resize(7, 0);
    numbers
}

/// One token as `Trade.Pool` has it, without its borrow index.
fn side(market: &Market, asset: MarketAsset) -> Vec<u128> {
    let (side, mut debt) = (market.side(asset), market.debt);
    let ledger = side.fees.ledger;
    let mut bucket = |isolated| {
        let (shares, principal) = public_debt(&mut debt, asset, isolated);
        [*shares, (*principal).into()]
    };
    let ([isolated, own], [fixed, lent]) = (bucket(true), bucket(false));
    vec![
        side.reserves.live_reserve,
        side.reserves.cash_reserve.into(),
        isolated,
        own,
        fixed,
        lent,
        ledger.funding_recognized,
        ledger.credited,
        ledger.protocol_unpaid,
        ledger.protocol_pending.into(),
        ledger.protocol_fraction_q64.into(),
        market.hlp_live_reserve(asset).unwrap(),
    ]
}
