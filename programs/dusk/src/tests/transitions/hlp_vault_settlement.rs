// hLP vaults across flash rescues, full recenter buckets and losses sold
// through the curve. A rescue resumes its vault at the equity its quote
// judged, so no principal may enter the pool until it settles. A loss sold
// through the curve settles the trade's own hLP plan before it shares the
// loss, so no vault pays for the trade's price move.
use crate::transitions::amm::{AmmSwapQuote as VsQuote, FinalizedSwapState as VsDone, SwapRequest as VsRequest};

fn vs_base_market(start_slot: u64) -> Market {
    let side = |decimals| MarketSide {
        asset_mint: Pubkey::new_unique(),
        hlp_mint: Pubkey::new_unique(),
        reserve_vault: Pubkey::new_unique(),
        collateral_vault: Pubkey::new_unique(),
        asset_decimals: decimals,
        ..MarketSide::default()
    };
    let config = MarketConfig {
        swap_fee_bps: 25,
        divergence_fee_share_cap_bps: 30,
        volatility_fee_share_cap_bps: 20,
        target_hlp_leverage_bps: 20_000,
        settlement_divergence_bps: 1_000,
        ema_half_life_ms: 60_000,
        directional_ema_half_life_ms: 60_000,
        curve_depth_ema_half_life_ms: 60_000,
        max_daily_borrow_bps: crate::state::MAX_DAILY_BORROW_BPS,
        global_health_contribution_cap_bps: 15_000,
        amm: AmmConfig {
            peak_amplification_nad: 10 * NAD,
            core_half_width_bps: 150,
            fade_width_bps: 475,
            center_ema_half_life_ms: 60_000,
            volatility_half_life_ms: 60_000,
            adjustment_step_nad: NAD / 1_000,
            volatility_shock_cap_nad: NAD / 10,
            volatility_cap_nad: NAD / 5,
            divergence_fee_coefficient_nad: 10 * NAD,
            volatility_fee_coefficient_nad: NAD / 10,
            compounding_fee_bps: 2_500,
            ..AmmConfig::default()
        },
        ..MarketConfig::default()
    };
    let mut market = Market::current_layout();
    market
        .initialize(
            Pubkey::new_unique(),
            Box::new(side(6)),
            Box::new(side(6)),
            config,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            [0; 32],
            Pubkey::new_unique(),
            PRICE_SCALE,
            0,
            start_slot,
            255,
        )
        .unwrap();
    market.protocol_interest_markup_bps = 2_000;
    market
}

fn vs_swap_out(market: &mut Market, asset_in: MarketAsset, amount_in: u64, slot: u64) -> u64 {
    use crate::transitions::amm::SwapRequest;
    market.accrue_interest_to_slot(slot).unwrap();
    let mut prep = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount_in,
        protocol_fee_bps: 0,
    }
    .prepare(market)
    .unwrap();
    let out = prep.quote.amount_out;
    prep.finalize_state(market, slot, 0, ProtocolAuctionSplit::default()).unwrap();
    market.book_protocol_interest(ProtocolAuctionSplit::default()).unwrap();
    out
}

fn vs_remove(market: &mut Market, srlp_amount: u64, slot: u64) -> crate::transitions::RemoveLiquidityReceipt {
    market.accrue_interest_to_slot(slot).unwrap();
    if market.amm.initialized
        && market.base_side.reserves.live_reserve > 0
        && market.quote_side.reserves.live_reserve > 0
        && !market.curve_wiped()
    {
        market.prepare_amm_for_swap(slot).unwrap();
        market.advance_one_amm_controller_target(slot).unwrap();
    }
    market.update_at_slot(slot).unwrap();
    let receipt = market.remove_liquidity(srlp_amount).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
    receipt
}

fn vs_deposit(m: &mut Market, base: u64, quote: u64, slot: u64) -> u64 {
    let r = m.add_liquidity(base, quote).unwrap();
    m.finalize_amm_transition_and_observe_risk(slot).unwrap();
    r.srlp_amount
}

fn vs_hlp(m: &mut Market, amount: u64, slot: u64) {
    m.deposit_single_sided(MarketAsset::Base, amount, 1).unwrap();
    m.finalize_amm_transition_and_observe_risk(slot).unwrap();
}

fn vs_quote(m: &Market, fee: LeverageCollateralFee) -> Result<(HlpFlashQuote, u128)> {
    m.price_hlp_flash_recovery(MarketAsset::Base, fee, fee)
}

fn vs_settle(m: &mut Market, q: HlpFlashQuote, resumed: u128, slot: u64) -> Result<()> {
    assert!(!q.full);
    m.settle_hlp_flash_recovery(q, resumed, slot).map(|_| ())
}

fn vs_market(mode: u8, compounding: u16, amp: u64) -> Market {
    let mut m = vs_base_market(1);
    m.config.amm.swap_fee_collect_mode = mode;
    m.config.amm.compounding_fee_bps = compounding;
    m.config.amm.peak_amplification_nad = amp * NAD;
    if amp == 1 {
        m.config.amm.core_half_width_bps = 0;
        m.config.amm.fade_width_bps = 0;
    }
    m
}

fn vs_thin_pool(mode: u8, compounding: u16, keep_bps: u64, slot: u64) -> (Market, u64) {
    let mut m = vs_market(mode, compounding, 10);
    let victim = vs_deposit(&mut m, 100_000_000_000, 100_000_000_000, 1);
    let early = vs_deposit(&mut m, 100_000_000_000_000, 100_000_000_000_000, 1);
    vs_hlp(&mut m, 100_000_000_000, 1);
    vs_swap_out(&mut m, MarketAsset::Base, 70_000_000_000_000, 2);
    for _ in 0..8 {
        let q_out = vs_swap_out(&mut m, MarketAsset::Base, 15_000_000_000_000, 500);
        vs_swap_out(&mut m, MarketAsset::Quote, q_out, 500);
    }
    vs_remove(&mut m, early - early / 10_000 * keep_bps, slot);
    (m, victim)
}

fn vs_swap_full(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64, protocol_fee_bps: u16) -> Result<(VsQuote, VsDone)> {
    let mut t = m.clone();
    t.accrue_interest_to_slot(slot)?;
    let mut prep = VsRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps,
    }
    .prepare(&mut t)?;
    let quote = prep.quote;
    let done = prep.finalize_state(&mut t, slot, protocol_fee_bps, ProtocolAuctionSplit::default())?;
    t.assert_market_invariants()?;
    t.assert_interest_ledgers()?;
    *m = t;
    Ok((quote, done))
}

fn vs_swap(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64) -> Result<(VsQuote, VsDone)> {
    vs_swap_full(m, asset_in, amount, slot, 0)
}

fn vs_due_deployment(m: &Market, from: u64, to: u64, step: u64) -> Option<u64> {
    let mut slot = from;
    while slot <= to {
        let mut t = m.clone();
        if t.accrue_interest_to_slot(slot).is_ok() && t.prepare_amm_for_swap(slot).is_ok() {
            let before = u128::from(t.base_side.reserves.protected_recenter_reserve) + u128::from(t.quote_side.reserves.protected_recenter_reserve);
            if t.advance_one_amm_controller_target(slot).unwrap_or(false) {
                let after = u128::from(t.base_side.reserves.protected_recenter_reserve) + u128::from(t.quote_side.reserves.protected_recenter_reserve);
                if after < before {
                    return Some(slot);
                }
            }
        }
        slot += step;
    }
    None
}

fn vs_exit_vault(m: &mut Market, slot: u64) -> u64 {
    let supply = m.base_hlp_vault.hlp_supply;
    let out = m.withdraw_single_sided(MarketAsset::Base, supply).unwrap().target_amount_out;
    m.finalize_amm_transition_and_observe_risk(slot).unwrap();
    m.assert_market_invariants().unwrap();
    m.assert_interest_ledgers().unwrap();
    out
}

fn vs_seed(market: &mut Market, debt_asset: MarketAsset, debt_amount: u64, collateral_amount: u64) -> LeveragePosition {
    let debt_before = market.debt.isolated_debt(debt_asset).unwrap();
    let debt_shares = market.debt.add_isolated_debt(debt_asset, debt_amount).unwrap();
    let debt_added = market.debt.isolated_debt(debt_asset).unwrap() - debt_before;
    let side = market.side_mut(debt_asset);
    side.reserves.cash_reserve -= debt_amount;
    side.reserves.live_reserve = side.reserves.live_reserve + debt_added - u128::from(debt_amount);
    let mut position = crate::transitions::empty_position();
    position.initialize(
        Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::default(), 0,
        debt_asset, collateral_amount, debt_amount, debt_amount, debt_amount, debt_shares, 20_000, 0, 0, 255,
    );
    match debt_asset.opposite() {
        MarketAsset::Base => market.debt.leverage_base_collateral += collateral_amount,
        MarketAsset::Quote => market.debt.leverage_quote_collateral += collateral_amount,
    }
    position
}

fn vs_sale_output(m: &Market, debt_asset: MarketAsset, sale: u64, slot: u64) -> Result<u64> {
    let mut q = m.clone();
    Ok(VsRequest { current_slot: slot, current_unix_timestamp: 0, asset_in: debt_asset.opposite(), reserve_credit: sale, protocol_fee_bps: 0 }
        .prepare_with_cash_policy(&mut q, crate::transitions::liquidity::SwapCashPolicy::LiquidationQuote)?
        .quote
        .amount_out)
}

fn vs_close(market: &Market, position: &LeveragePosition, asset: MarketAsset, slot: u64) -> Result<(Market, VsDone, VsQuote)> {
    use crate::transitions::{flash_liquidation::LiquidationPositionRef, liquidity::SwapCashPolicy};
    let mut t = market.clone();
    let allocation = t.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(position), asset, position.debt_shares)?;
    let mut swap = VsRequest { current_slot: slot, current_unix_timestamp: 0, asset_in: asset.opposite(), reserve_credit: position.collateral_amount, protocol_fee_bps: 0 }
        .prepare_with_cash_policy(&mut t, SwapCashPolicy::LiquidationQuote)?;
    let quote = swap.quote;
    let repayment = quote.amount_out.min(allocation.debt);
    let policy = SwapCashPolicy::SettleLiquidation {
        debt_asset: asset, isolated: true, full: true, shares: allocation.shares, principal_removed: allocation.principal,
        debt_reduced: allocation.debt, repayment, junior_loss_cap: None,
    };
    swap.bind_liquidation(&mut t, policy)?;
    let credit = crate::transitions::LeverageSwapFeeCredit::from_total_actual_credit(&swap.leverage_quote(), quote.fee.claimable_fee_debit)?;
    let done = swap.apply(&mut t, policy, credit, slot, 0, ProtocolAuctionSplit::default(), None)?;
    Ok((t, done, quote))
}

/// A liquidation sold through the curve that also writes off accrued
/// interest settles. The protocol's share of that interest leaves the ledger
/// and the live reserve together, so the trade's own hLP plan, settled before
/// the loss, still matches the reserves.
#[test]
fn a_curve_sold_close_that_writes_off_accrued_interest_settles() {
    use crate::transitions::{flash_liquidation::LiquidationPositionRef, liquidity::SwapCashPolicy};
    let fee = LeverageCollateralFee::default();
    let asset = MarketAsset::Quote;
    let mut written_off = 0;
    for wait in [0_u64, 216_000, 1_512_000] {
        for push in [150_000_000_000_u64, 250_000_000_000, 400_000_000_000] {
            let mut m = vs_base_market(1);
            vs_deposit(&mut m, 400_000_000_000, 400_000_000_000, 1);
            vs_hlp(&mut m, 100_000_000_000, 1);
            let mut slot = 200_000_u64;
            m.update_at_slot(slot).unwrap();
            let mut pos = crate::state::BorrowPosition::default();
            pos.clear_liquidation_auction();
            m.deposit_collateral(&mut pos, MarketAsset::Base, 2_000_000_000).unwrap();
            m.borrow(&mut pos, asset, 1_000_000_000, 0, slot).unwrap();
            slot += wait;
            m.update_at_slot(slot).unwrap();
            if vs_swap(&mut m, MarketAsset::Base, push, slot).is_err() {
                continue;
            }
            slot += 20_000;
            m.update_at_slot(slot).unwrap();
            vs_swap_out(&mut m, MarketAsset::Base, 1_000_000, slot);
            slot += 5_000;
            m.update_at_slot(slot).unwrap();
            let p = LiquidationPositionRef::Borrow(&pos);
            let Ok(q) = m.quote_flash_liquidation(&p, asset, 0, true, fee, fee, fee) else {
                continue;
            };
            let terms = m.flash_amm_settlement_terms(&p, asset, q, fee).unwrap();
            let mut swap = VsRequest {
                current_slot: slot,
                current_unix_timestamp: 0,
                asset_in: asset.opposite(),
                reserve_credit: q.collateral_credit,
                protocol_fee_bps: 0,
            }
            .prepare_with_cash_policy(&mut m, SwapCashPolicy::LiquidationQuote)
            .unwrap();
            assert!(swap.quote.amount_out >= terms.obligation);
            let policy = SwapCashPolicy::SettleLiquidation {
                debt_asset: asset,
                isolated: false,
                full: q.full,
                shares: terms.allocation.shares,
                principal_removed: terms.allocation.principal,
                debt_reduced: terms.allocation.debt,
                repayment: terms.repayment,
                junior_loss_cap: None,
            };
            swap.bind_liquidation(&m, policy).unwrap();
            let credit = crate::transitions::LeverageSwapFeeCredit::from_total_actual_credit(
                &swap.leverage_quote(),
                swap.quote.fee.claimable_fee_debit,
            )
            .unwrap();
            let done = swap
                .apply(&mut m, policy, credit, slot, 0, ProtocolAuctionSplit::default(), None)
                .unwrap_or_else(|e| panic!("wait {wait} push {push}: {e:?}"));
            m.assert_market_invariants().unwrap();
            if done.lifecycle.interest_written_off > 0 && done.lifecycle.protocol_written_off > 0 {
                written_off += 1;
            }
        }
    }
    assert!(written_off > 0, "the fixture needs a write-off of accrued interest");
}

/// A close whose sale pays a vault's funding scales the priced point down,
/// and the loss after it reads the curve refit there: a one-atom loss beside
/// a vault that owes 30% funding settles.
#[test]
fn a_loss_after_a_sale_that_paid_vault_funding_settles() {
    let mut m = vs_market(0, 0, 10);
    m.add_liquidity(23_084_944_815, 23_084_944_815).unwrap();
    m.finalize_amm_transition_and_observe_risk(1).unwrap();
    m.deposit_single_sided(MarketAsset::Base, 21_152_113_836, 1).unwrap();
    m.finalize_amm_transition_and_observe_risk(1).unwrap();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        if m.hlp_funding_debt(asset).unwrap() > 0 {
            let add = u128::from(NAD) * 3_000 / 10_000;
            match asset {
                MarketAsset::Base => m.debt.base_borrow_index_nad += add,
                MarketAsset::Quote => m.debt.quote_borrow_index_nad += add,
            }
            m.recognize_interest(asset).unwrap();
        }
    }
    m.accrue_interest_to_slot(3).unwrap();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let cash = m.side(asset).reserves.cash_reserve;
        vs_seed(&mut m, asset, cash / 2, 1);
    }
    m.accrue_interest_to_slot(3).unwrap();
    m.assert_market_invariants().unwrap();
    let sale = 13_415_729_687;
    let out = vs_sale_output(&m, MarketAsset::Quote, sale, 3).unwrap();
    let position = vs_seed(&mut m, MarketAsset::Quote, out + 1, sale);
    let (closed, done, _) = vs_close(&m, &position, MarketAsset::Quote, 3).unwrap();
    assert!(done.lifecycle.socialized_principal_loss > 0);
    closed.assert_market_invariants().unwrap();
}

/// A liquidation sold through the curve with a shortfall charges an hLP vault
/// only its share of the loss: the trade's price move is settled with the
/// trade's own plan first. A one-atom loss used to cost the vault 6.6% to
/// 10.6% on a 40k sale from a 100k pool.
#[test]
fn a_curve_sold_loss_charges_a_vault_only_its_share() {
    for compounding in [0_u16, 2_500] {
        for vault in [MarketAsset::Base, MarketAsset::Quote] {
            for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
                let mut m = vs_market(0, compounding, 10);
                m.add_liquidity(100_000_000_000, 100_000_000_000).unwrap();
                m.finalize_amm_transition_and_observe_risk(1).unwrap();
                m.deposit_single_sided(vault, 50_000_000_000, 1).unwrap();
                m.finalize_amm_transition_and_observe_risk(1).unwrap();
                let supply = match vault {
                    MarketAsset::Base => m.base_hlp_vault.hlp_supply,
                    MarketAsset::Quote => m.quote_hlp_vault.hlp_supply,
                };
                let sale = 40_000_000_000;
                let out = vs_sale_output(&m, debt_asset, sale, 2).unwrap();
                let close = |debt: u64| {
                    let mut t = m.clone();
                    let p = vs_seed(&mut t, debt_asset, debt, sale);
                    let (t, done, _) = vs_close(&t, &p, debt_asset, 2).unwrap();
                    t.assert_market_invariants().unwrap();
                    (t.quote_hlp_withdrawal(vault, supply).unwrap(), done.lifecycle.socialized_principal_loss)
                };
                let (no_loss, none) = close(out);
                let (one_atom, loss) = close(out + 1);
                assert_eq!(none, 0);
                assert!(loss > 0);
                assert!(
                    no_loss.abs_diff(one_atom) <= no_loss / 100_000,
                    "compounding {compounding} vault {vault:?} debt {debt_asset:?}: {no_loss} -> {one_atom}"
                );
            }
        }
    }
}

/// After a write-off the stored curve is the curve of the point the close
/// leaves, with fee compounding off as well as on.
#[test]
fn a_write_off_leaves_a_refit_curve() {
    for compounding in [0_u16, 2_500] {
        for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
            for loss in [1_u64, 1_000_000, 10_000_000_000] {
                let mut m = vs_market(0, compounding, 10);
                m.add_liquidity(100_000_000_000, 100_000_000_000).unwrap();
                m.finalize_amm_transition_and_observe_risk(1).unwrap();
                m.deposit_single_sided(MarketAsset::Base, 50_000_000_000, 1).unwrap();
                m.finalize_amm_transition_and_observe_risk(1).unwrap();
                let sale = 20_000_000_000;
                let out = vs_sale_output(&m, debt_asset, sale, 2).unwrap();
                let p = vs_seed(&mut m, debt_asset, out + loss, sale);
                let (t, done, _) = vs_close(&m, &p, debt_asset, 2).unwrap();
                assert!(done.lifecycle.socialized_principal_loss > 0);
                let mut fresh = t.clone();
                fresh.checkpoint_amm_neutral_inventory_raw(2, None).unwrap();
                let depth = |m: &Market| {
                    let c = &m.amm.concentrated_curve_cache;
                    c.tail_liquidity + c.concentrated_liquidity
                };
                assert_eq!(depth(&t), depth(&fresh), "compounding {compounding} debt {debt_asset:?} loss {loss}");
            }
        }
    }
}

/// What \`begin_hlp_flash\` runs before it prices a rescue: interest, the AMM
/// clock and ramp, and the slot's center-move decision.
fn vs_begin_state(m: &mut Market, slot: u64) {
    m.accrue_interest_to_slot(slot).unwrap();
    m.prepare_amm_for_swap(slot).unwrap();
    m.advance_one_amm_controller_target(slot).unwrap();
}

/// A rescue begins with the slot's center-move decision, so a due bucket
/// deployment happens before the rescue is priced, and nothing in the same
/// transaction can deploy the bucket or move the center afterwards: a push
/// inside a rescue, the settle and the trade back leave both as begin left
/// them, and the round trip pays no more than without the rescue.
#[test]
fn a_flash_rescue_begins_with_the_slots_center_decision() {
    let fee = LeverageCollateralFee::default();
    let mut rescued = 0;
    for compounding in [0_u16, 2_500] {
        for (keep_bps, funding_bps) in [(0_u64, 0_u128), (30, 0), (300, 0), (0, 3_000), (30, 3_000), (300, 3_000)] {
            let (mut m, _) = vs_thin_pool(0, compounding, keep_bps, 5_500);
            // Funding owed past the vault's claim keeps it rescuable after
            // the bucket deploys.
            if funding_bps > 0 {
                m.debt.quote_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000;
                m.recognize_interest(MarketAsset::Quote).unwrap();
            }
            let slot = vs_due_deployment(&m, 5_501, 5_700, 1).expect("a funded center move is due");
            let bucket = m.base_side.reserves.protected_recenter_reserve + m.quote_side.reserves.protected_recenter_reserve;
            vs_begin_state(&mut m, slot);
            assert_eq!(m.amm.last_adjustment_slot, slot, "compounding {compounding} keep {keep_bps}");
            let decided = m.base_side.reserves.protected_recenter_reserve + m.quote_side.reserves.protected_recenter_reserve;
            assert!(decided < bucket, "compounding {compounding} keep {keep_bps}: the due move did not deploy at begin");
            let Ok((hq, res)) = vs_quote(&m, fee) else { continue };
            let center = m.amm.center_price_e18;
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                let size = (m.side(asset_in).reserves.live_reserve / 10) as u64;
                let round_trip = |rescue: bool| {
                    let mut t = m.clone();
                    if rescue {
                        t.begin_hlp_flash_recovery(hq).unwrap();
                    }
                    let (pushed, _) = vs_swap(&mut t, asset_in, size, slot).unwrap();
                    if rescue {
                        vs_settle(&mut t, hq, res, slot).unwrap();
                    }
                    let (back, _) = vs_swap(&mut t, asset_in.opposite(), pushed.amount_out, slot).unwrap();
                    (back.amount_out, t)
                };
                let (plain, _) = round_trip(false);
                let (inside, t) = round_trip(true);
                assert_eq!(t.amm.center_price_e18, center, "compounding {compounding} keep {keep_bps}");
                let left = t.base_side.reserves.protected_recenter_reserve + t.quote_side.reserves.protected_recenter_reserve;
                assert!(left >= decided, "compounding {compounding} keep {keep_bps}: the bucket deployed after begin");
                assert!(inside < size && inside <= plain + plain / 1_000_000, "compounding {compounding} keep {keep_bps}: {size} -> {inside} (plain {plain})");
            }
            rescued += 1;
        }
    }
    assert!(rescued > 0, "the fixture needs a rescue that opens after the decision");
}

/// A flash rescue resumes its vault at the equity its quote judged, so no
/// principal enters the pool until it settles: an srLP deposit is refused and
/// LP fees are paid out instead of compounded. A swap inside the rescue then
/// leaves the vault and the other LPs where the same swap after it does.
#[test]
fn no_principal_enters_the_pool_while_a_flash_rescue_is_open() {
    let fee = LeverageCollateralFee::default();
    for compounding in [0_u16, 2_500] {
        let slot = 5_500;
        let (mut m, victim) = vs_thin_pool(0, compounding, 30, slot);
        vs_begin_state(&mut m, slot);
        let (hq, res) = vs_quote(&m, fee).expect("a rescue opens");
        let read = |mut t: Market| {
            let exit = vs_exit_vault(&mut t, slot);
            (exit, srlp_principal_amount(&t, MarketAsset::Base, victim))
        };
        let size = 1_000_000_000;
        let mut first = m.clone();
        first.begin_hlp_flash_recovery(hq).unwrap();
        vs_settle(&mut first, hq, res, slot).unwrap();
        let (open, _) = vs_swap(&mut first, MarketAsset::Base, size, slot).unwrap();
        assert_eq!(open.fee.compounded_fee_debit > 0, compounding > 0);
        let first = read(first);

        let mut inside = m.clone();
        inside.begin_hlp_flash_recovery(hq).unwrap();
        let refused = inside.clone().add_liquidity(1_000_000_000, 1_000_000_000).err().expect("an srLP deposit inside the rescue");
        assert!(format!("{refused:?}").contains("LiquidationSessionActive"), "{refused:?}");
        let (paid, _) = vs_swap(&mut inside, MarketAsset::Base, size, slot).unwrap();
        assert_eq!(paid.fee.compounded_fee_debit, 0);
        assert!(paid.fee.claimable_fee_debit > 0);
        vs_settle(&mut inside, hq, res, slot).unwrap();
        let inside = read(inside);
        assert!(first.0.abs_diff(inside.0) <= first.0 / 100_000, "compounding {compounding}: vault {first:?} {inside:?}");
        assert!(first.1.abs_diff(inside.1) <= first.1 / 100_000, "compounding {compounding}: other LP {first:?} {inside:?}");
    }
}


/// A swap's surcharge split is judged on the trade before its recovery bonus,
/// as the quote judged it: a swap whose bonus meets a nearly full bucket
/// settles.
#[test]
fn a_recovery_bonus_beside_a_nearly_full_bucket_settles() {
    let mut exercised = 0;
    for keep_bps in [30_u64, 100, 300] {
        for slot in [10_000_000_u64, 20_000_000] {
            let (m, _) = vs_thin_pool(1, 0, keep_bps, slot);
            let (live, bucket) = (
                m.base_side.reserves.live_reserve as u64,
                m.base_side.reserves.protected_recenter_reserve,
            );
            let quote_for = |size: u64| {
                let mut t = m.clone();
                vs_swap(&mut t, MarketAsset::Quote, size, slot).map(|(q, _)| q)
            };
            let (mut lo, mut hi) = (1_000_u64, m.quote_side.reserves.live_reserve as u64 * 200);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                match quote_for(mid) {
                    Ok(q) if q.gross_amount_out < live.saturating_sub(bucket) => lo = mid,
                    _ => hi = mid,
                }
            }
            let steps = 400_u64;
            for i in 0..steps {
                let size = lo - lo / 10 + lo / 5 / steps * i;
                match quote_for(size) {
                    Ok(q) => {
                        if q.recovery.bonus_output > 0
                            && q.fee.retained_surcharge > 0
                            && q.fee.retained_surcharge < q.fee.dynamic_surcharge_debit
                        {
                            exercised += 1;
                        }
                    }
                    Err(e) => assert!(
                        !format!("{e:?}").contains("BrokenInvariant"),
                        "keep {keep_bps} slot {slot} size {size}: {e:?}"
                    ),
                }
            }
        }
    }
    assert!(exercised > 0, "the fixture needs a bonus beside a partly full bucket");
}
