use super::super::*;
use super::{exposure, grow, lend, pool, positions::Position, public_debt, rebuilt, start_state, Vectors, ASSETS};
use crate::{
    constants::HLP_TERMINAL_CALLER_BPS,
    state::LiquidationLossAllocation,
    transitions::{InterestSource, LeverageCollateralFee},
};
use rand::Rng;

/// `cargo test -p dusk --lib formal::terminal -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn terminal() {
    let mut v = Vectors::new("terminal");
    for _ in 0..1_500 * v.scale {
        closes(&mut v);
        for _ in 0..4 {
            shares(&mut v);
            checkpoints(&mut v);
        }
    }
}

fn vault(market: &Market, target: MarketAsset) -> &HlpVault {
    match target {
        MarketAsset::Base => &market.base_hlp_vault,
        MarketAsset::Quote => &market.quote_hlp_vault,
    }
}

fn vault_mut(market: &mut Market, target: MarketAsset) -> &mut HlpVault {
    match target {
        MarketAsset::Base => &mut market.base_hlp_vault,
        MarketAsset::Quote => &mut market.quote_hlp_vault,
    }
}

fn index_mut(market: &mut Market, asset: MarketAsset) -> &mut u128 {
    match asset {
        MarketAsset::Base => &mut market.debt.base_borrow_index_nad,
        MarketAsset::Quote => &mut market.debt.quote_borrow_index_nad,
    }
}

/// Credited interest that belongs to nobody but the ledger, with its cash.
fn credit(market: &mut Market, asset: MarketAsset, amount: u64) {
    let side = market.side_mut(asset);
    side.fees.ledger.credited += u128::from(amount);
    side.reserves.live_reserve += u128::from(amount);
    side.reserves.cash_reserve = side.reserves.cash_reserve.saturating_add(amount);
}

/// A vault near insolvency or in a wiped market, with interest held for its creditors.
fn distressed(v: &mut Vectors) -> Option<(Market, MarketAsset)> {
    let (mut market, ..) = pool(v)?;
    let first = v.pick(&ASSETS);
    let target = [first, first.opposite()]
        .into_iter()
        .find(|&target| vault(&market, target).srlp_shares > 0)?;
    let borrowed = target.opposite();
    if v.rng.gen_bool(0.7) {
        let index = *index_mut(&mut market, borrowed);
        let growth = v.pick(&[10_u128, 300, 3_000, 10_000, 20_000]);
        let growth = v.near(growth, 1.0);
        *index_mut(&mut market, borrowed) = index + index * growth / 10_000;
        market.recognize_interest(borrowed).ok()?;
    }
    // Public borrowers hold part of the cash, sometimes all of it.
    if v.rng.gen_bool(0.5) {
        let cash = market.side(borrowed).reserves.cash_reserve;
        let left = v.small(20);
        let amount = v.pick(&[cash / 2, cash - cash / 1_000, cash.saturating_sub(left), cash]);
        lend(&mut market, borrowed, amount, false)?;
    }
    // The reference price around the pool's own.
    let spot = market.current_concentrated_spot_price_e18().ok()??;
    let spread = v.pick(&[0.001, 0.1, 1.0, 3.0]);
    let price = v.near(spot, spread).max(1);
    market.risk.base_price_ema_e18 = price;
    market.risk.quote_price_ema_e18 = Price::invert(price, Rounding::Down).ok()?;
    // An interest deficit lets anyone wind a vault down.
    if v.rng.gen_bool(0.5) {
        let side = &mut market.side_mut(target).fees.ledger;
        side.deficit += 1_000;
        side.credited += 1_000;
    }
    let supply = vault(&market, target).hlp_supply;
    let burned = v.small(40).min(supply / 2);
    if v.rng.gen_bool(0.5) {
        let vault = vault_mut(&mut market, target);
        vault.hlp_supply -= burned;
        vault.forfeited_hlp_supply += burned;
    }
    let claims = ASSETS.map(|asset| hlp_full_underlying_amount(&market, target, asset).unwrap_or(0));
    for (asset, claim) in ASSETS.into_iter().zip(claims) {
        let (part, free) = (v.near(u128::from(claim / 50), 4.0) as u64, v.small(40));
        let held = v.pick(&[0, part, part, free]);
        credit(&mut market, asset, held);
        match asset {
            MarketAsset::Base => vault_mut(&mut market, target).held_base_interest = held,
            MarketAsset::Quote => vault_mut(&mut market, target).held_quote_interest = held,
        }
    }
    market.assert_market_invariants().ok()?;
    Some((market, target))
}

/// What a close moves for one token: credited to holders and owed to the protocol.
fn moved(before: &Market, after: &Market, asset: MarketAsset) -> [i128; 2] {
    let ledger = |market: &Market| market.side(asset).fees.ledger;
    [
        ledger(after).credited as i128 - ledger(before).credited as i128,
        i128::from(ledger(after).protocol_pending) - i128::from(ledger(before).protocol_pending),
    ]
}

fn closes(v: &mut Vectors) {
    let Some((market, target)) = distressed(v) else { return };
    let borrowed = target.opposite();
    let slot = market.current_risk_slot();
    let unit = |asset: MarketAsset| market.normalize_amount(1, market.side(asset).asset_decimals).unwrap();
    let mark = |risk: &crate::state::Risk| match target {
        MarketAsset::Base => risk.base_price_ema_e18,
        MarketAsset::Quote => risk.quote_price_ema_e18,
    };
    let Ok(risk) = market.current_risk_at_slot(slot) else {
        return;
    };
    let price = mark(&risk);
    let (held_target, held_borrowed) = vault(&market, target).held_interest(target);
    let terms = [unit(target), unit(borrowed), price];

    let worth = market
        .hlp_ema_collateral_value_in_borrowed(target, held_target, 0, Some(slot))
        .unwrap_or(0);
    let all = u128::from(worth) + u128::from(held_borrowed);
    for _ in 0..4 {
        let (near, free) = (v.near(all, 1.0) as u64, v.small(50));
        let shortfall = v.pick(&[near, near, free, all as u64]);
        let input = [
            &terms[..],
            &[held_target.into(), held_borrowed.into(), shortfall.into()],
        ]
        .concat();
        v.line("held_interest", &input, || {
            let used = market.plan_held_hlp_interest(target, shortfall, slot)?;
            Ok([used.target, used.borrowed, used.value].map(|x| x.to_string()).to_vec())
        });
    }
    native(v, &market, target, slot, &terms);
    flash(v, &market, target, slot, &terms);
    recover(v, &market, target, slot);
}

/// Observe the boundary before rebuilding, then run the actual complete close
/// from the original state. No decision or final receipt feeds the model.
fn record_survivor(
    v: &mut Vectors,
    before: &Market,
    waterfall: &Market,
    plan: HlpTerminalWaterfallPlan,
    loss: &HlpTerminalWaterfallReceipt,
) {
    let target = plan.target_asset;
    let other = target.opposite();
    let mut basis = waterfall.clone();
    let was_wiped = before.curve_wiped();
    let wiped = basis.curve_wiped();
    let live = !was_wiped && !wiped;
    if live && basis.integrated_curve_state_nad().is_err() {
        basis.freeze_negative_hlp_vaults().unwrap();
    }
    let fits = live && basis.integrated_curve_state_nad().is_ok();
    let survivor = vault(&basis, other);
    let input: [u128; 15] = [
        was_wiped.into(),
        wiped.into(),
        fits.into(),
        before.side(target).reserves.cash_reserve.into(),
        before.curve_reserve(target).unwrap().into(),
        plan.expected_srlp_shares.into(),
        plan.expected_srlp_supply.into(),
        basis.curve_reserve(target).unwrap().into(),
        basis.normalize_amount(1, basis.side(target).asset_decimals).unwrap(),
        basis.base_side.shares.srlp_supply.into(),
        survivor.srlp_shares.into(),
        survivor.hlp_live_reserve(target).into(),
        basis.hlp_frozen(other).into(),
        survivor.write_off_recovery_exempt.into(),
        basis.amm.bucket_price_anchor.into(),
    ];
    v.line("terminal_survivor", &input, || {
        let mut end = before.clone();
        let result = plan.consume(&mut end, u64::MAX);
        let pending = fits && basis.hlp_residual_pending()?;
        let mut receipt = match result {
            Err(anchor_lang::error::Error::AnchorError(e))
                if e.error_code_number == u32::from(ErrorCode::HlpCloseNeedsFlash) =>
            {
                return Ok([2, pending as u128, plan.target_claim.into(), 0, 0, 0, 0, 0]
                    .map(|x| x.to_string())
                    .to_vec());
            }
            other => other?,
        };
        let rebuilt = receipt.rebuild.take().is_some();
        assert_eq!(&receipt, loss);
        end.assert_market_invariants()?;
        let survivor = vault(&end, other);
        let ordinary = end
            .base_side
            .shares
            .srlp_supply
            .checked_sub(survivor.srlp_shares)
            .ok_or(ErrorCode::BrokenInvariant)?;
        let done = vault(&end, target);
        let out: [u128; 8] = [
            rebuilt.into(),
            pending.into(),
            plan.target_claim.into(),
            ordinary.into(),
            survivor.write_off_recovery_exempt.into(),
            end.amm.bucket_price_anchor.into(),
            (done.srlp_shares == 0 && done.debt_shares == 0 && done.terminal_settled).into(),
            (rebuilt && end.hlp_residual_pending()?).into(),
        ];
        Ok(out.map(|x| x.to_string()).to_vec())
    });
}

fn native(v: &mut Vectors, market: &Market, target: MarketAsset, slot: u64, terms: &[u128; 3]) {
    let borrowed = target.opposite();
    let mut after = market.clone();
    let protocol = v.pick(&[0, 2_000]);
    let Ok(plan) = after.prepare_terminal_hlp_waterfall(target, slot, 0, protocol) else {
        return;
    };
    let before = after.clone();
    let cohort = *vault(&before, target);
    let owed = plan.expected_debt_principal.min(plan.debt);
    let loss = LiquidationLossAllocation::quote(owed, plan.debt, plan.reference_recovery_in_borrowed).unwrap();
    let removed = u128::from(loss.interest_paid + loss.interest_canceled);
    let shares = before
        .side(borrowed)
        .fees
        .ledger
        .clone()
        .settle(InterestSource::Funding, removed, loss.interest_paid);
    let Ok((_, protocol_lost)) = shares else { return };
    // Check the entire waterfall even when the following step requests a flash close.
    let receipt = plan.consume_waterfall(&mut after, u64::MAX);
    if let Ok(loss) = &receipt {
        record_survivor(v, &before, &after, plan, loss);
    }
    let paid = receipt.as_ref().map_or(0, |receipt| receipt.protocol_paid);
    let (held_target, held_borrowed) = cohort.held_interest(target);
    let input = [
        &terms[..],
        &[
            plan.debt,
            plan.expected_debt_principal,
            plan.target_claim,
            plan.borrowed_claim,
            plan.sale_output,
        ]
        .map(u128::from),
        &[held_target, held_borrowed, before.side(borrowed).reserves.cash_reserve].map(u128::from),
        &[
            u128::from(HLP_TERMINAL_CALLER_BPS),
            cohort.hlp_supply.into(),
            cohort.principal_supply().unwrap().into(),
        ],
        &[
            paid.into(),
            protocol_lost,
            before.side(target).reserves.cash_reserve.into(),
        ],
    ]
    .concat();
    v.line("terminal_close", &input, || {
        let receipt = receipt?;
        // The reported loss is the tightest limit a caller can set.
        let limit = receipt.socialized_loss;
        require!(
            plan.consume_waterfall(&mut before.clone(), limit).is_ok(),
            ErrorCode::BrokenInvariant
        );
        require!(
            limit == 0 || plan.consume_waterfall(&mut before.clone(), limit - 1).is_err(),
            ErrorCode::BrokenInvariant
        );
        after.assert_market_invariants()?;
        let used = plan.held_use;
        let (borrowed_side, target_side) = (moved(&before, &after, borrowed), moved(&before, &after, target));
        let holders = [
            borrowed_side[0] + i128::from(used.borrowed),
            target_side[0] + i128::from(used.target),
        ];
        let protocol = [borrowed_side[1] - i128::from(paid), target_side[1]];
        let fields = [
            used.target,
            used.borrowed,
            used.value,
            receipt.interest_paid,
            receipt.interest_canceled,
        ];
        let fields = fields
            .into_iter()
            .chain([receipt.caller_bounty, receipt.socialized_loss]);
        Ok(fields
            .map(i128::from)
            .chain(holders)
            .chain(protocol)
            .map(|x| x.to_string())
            .collect())
    });

    // Any split of a claim at any price, on the same vault.
    for _ in 0..4 {
        let (claim, sale) = (v.small(50), v.small(50));
        let (all, free) = (claim + sale, v.small(50));
        let plan = HlpTerminalWaterfallPlan {
            borrowed_claim: claim,
            target_claim: v.small(50),
            sale_output: sale,
            ..plan
        };
        let remainder = v.pick(&[free, free, all, sale, sale / 3, all.saturating_add(1), 1]);
        let mut paid = before.clone();
        let vault = vault_mut(&mut paid, target);
        vault.hlp_supply = vault.principal_supply().unwrap();
        vault.forfeited_hlp_supply = 0;
        let start = paid.clone();
        v.line(
            "wind_down_remainder",
            &[claim, plan.target_claim, sale, remainder],
            || {
                plan.return_wind_down_remainder(&mut paid, remainder)?;
                Ok([borrowed, target]
                    .map(|asset| moved(&start, &paid, asset)[0].to_string())
                    .to_vec())
            },
        );
    }
}

fn flash(v: &mut Vectors, market: &Market, target: MarketAsset, slot: u64, terms: &[u128; 3]) {
    let borrowed = target.opposite();
    let fee = LeverageCollateralFee::default();
    let Ok(quote) = market.quote_hlp_flash_recovery(target, fee, fee) else {
        return;
    };
    if !quote.full {
        return;
    }
    let mut before = market.clone();
    if before.begin_hlp_flash_recovery(quote).is_err() {
        return;
    }
    // Any payment settles; the session's own is only one of them.
    let near = v.near(quote.reserve_credit.into(), 1.0) as u64;
    let quote = HlpFlashQuote {
        reserve_credit: v.pick(&[quote.reserve_credit, near, near]),
        ..quote
    };
    let cohort = *vault(&before, target);
    let debt = Debt::shares_to_debt(cohort.debt_shares, before.debt.borrow_index(borrowed)).unwrap();
    let mut after = before.clone();
    let settled = after.settle_terminal_hlp_flash(quote, u64::MAX, slot);
    let paid = settled
        .as_ref()
        .map_or(0, |settled| settled.base.protocol_paid + settled.quote.protocol_paid);
    let (held_target, held_borrowed) = cohort.held_interest(target);
    let input = [
        &terms[..],
        &[
            debt,
            cohort.debt_principal.into(),
            quote.borrowed_claim.into(),
            quote.reserve_credit.into(),
        ],
        &[held_target, held_borrowed, before.side(borrowed).reserves.cash_reserve].map(u128::from),
        &[
            cohort.hlp_supply.into(),
            cohort.principal_supply().unwrap().into(),
            paid.into(),
        ],
    ]
    .concat();
    v.line("terminal_flash", &input, || {
        let settled = settled?;
        after.assert_market_invariants()?;
        let loss = settled.loss;
        let fields = [
            loss.principal_repaid,
            loss.interest_paid,
            loss.principal_written_off,
            loss.interest_canceled,
        ];
        let protocol = moved(&before, &after, borrowed)[1] - i128::from(paid);
        let fields = fields
            .into_iter()
            .chain([loss.surplus, settled.surplus])
            .map(i128::from);
        Ok(fields.chain([protocol]).map(|x| x.to_string()).collect())
    });
}

/// A position is liquidated for some recovery. What it leaves unpaid widens each vault's gap.
fn recover(v: &mut Vectors, market: &Market, target: MarketAsset, slot: u64) {
    let mut market = market.clone();
    let asset = v.pick(&[target.opposite(), target.opposite(), target]);
    let cash = market.side(asset).reserves.cash_reserve;
    let amount = v.pick(&[cash / 2, cash / 100, cash / 10_000]);
    let isolated = v.rng.gen::<bool>();
    let Some((shares, lent)) = lend(&mut market, asset, amount, isolated) else {
        return;
    };
    let collateral = 4 + v.small(50);
    let mut position = Position::new(isolated, asset, (shares, lent), collateral);
    if isolated {
        *exposure(&mut market, asset.opposite()) += collateral + v.small(40);
    }
    if v.rng.gen() && grow(v, &mut market).is_none() {
        return;
    }

    let Ok(before) = hlp_recovery_gaps(&market) else { return };
    for (target, gap) in ASSETS.into_iter().zip(before) {
        let (near, free) = (v.near(gap.into(), 1.0) as u64, v.small(40));
        vault_mut(&mut market, target).write_off_recovery_exempt = v.pick(&[0, near, free]);
    }
    let old = ASSETS.map(|target| vault(&market, target).write_off_recovery_exempt);
    let full = shares < 2 || v.pick(&[true, true, false]);
    let part = v.near(shares / 2, 1.0).clamp(1, shares.max(2) - 1);
    let (burned, debit) = if full {
        (shares, collateral)
    } else {
        (part, collateral / 3)
    };
    let Ok(allocation) = market.liquidation_debt_allocation(&position.as_ref(), asset, burned) else {
        return;
    };
    let debt = allocation.debt;
    let some = v.near(debt.into(), 0.3) as u64;
    let recovery = v.pick(&[0, debt / 2, debt.saturating_sub(1), debt, some, some]);
    let recovery = if full { recovery } else { recovery.max(debt) };
    let index = market.debt.borrow_index(asset);
    let (total, principal) = public_debt(&mut market.debt, asset, isolated);
    let mut input: Vec<u128> = vec![
        isolated.into(),
        *total,
        (*principal).into(),
        index,
        shares,
        lent.into(),
        burned,
        collateral.into(),
        debit.into(),
        recovery.into(),
        (*exposure(&mut market, asset.opposite())).into(),
    ];
    let (settled, snapshot) = crate::transitions::amm::loss_inputs::capture(|| {
        market.settle_flash_recovery(&mut position.as_mut(), asset, allocation, debit, recovery, full, slot)
    });
    input.extend(snapshot.inventory);
    let done = settled.is_ok();
    v.line("recovery_settled", &input, || {
        let loss = settled?.0;
        market.assert_market_invariants()?;
        let principal = match &position {
            Position::Leverage(open) => open.debt_principal,
            Position::Borrow(open, _) => open.principal(asset).into(),
        };
        let held = [
            position.as_ref().shares(asset),
            principal,
            position.as_ref().collateral(asset).into(),
        ];
        let (total, principal) = public_debt(&mut market.debt, asset, isolated);
        let totals = [*total, (*principal).into()];
        let losses = [
            loss.principal_repaid,
            loss.interest_paid,
            loss.principal_written_off,
            loss.interest_canceled,
        ];
        let kept = u128::from(*exposure(&mut market, asset.opposite()));
        let out = losses
            .into_iter()
            .map(u128::from)
            .chain(held)
            .chain(totals)
            .chain([kept]);
        Ok(out.map(|value| value.to_string()).collect())
    });
    if !done || recovery >= debt {
        return;
    }
    // What the next trade finds, and the hedges it would rebuild.
    if !market.curve_wiped() {
        start_state(v, &market);
        rebuilt(v, &market);
    }
    let after = hlp_recovery_gaps(&market).unwrap();
    for (i, target) in ASSETS.into_iter().enumerate() {
        // The loss can freeze a vault, whose gap then reads zero.
        if market.hlp_frozen(target) {
            continue;
        }
        let new = vault(&market, target).write_off_recovery_exempt;
        v.line("write_off_exempt", &[old[i], before[i], after[i]], || {
            Ok(vec![new.to_string()])
        });
    }
}

/// What the holders of live receipts get of a surplus.
fn shares(v: &mut Vectors) {
    let (live, burned, cash) = (v.small(63), v.small(62), v.small(64));
    let mut market = Market::default();
    market.base_hlp_vault.hlp_supply = live;
    market.base_hlp_vault.forfeited_hlp_supply = v.pick(&[0, burned]);
    market.quote_side.reserves.cash_reserve = cash;
    market.quote_side.reserves.live_reserve = cash.into();
    let principal = market.base_hlp_vault.principal_supply().unwrap();
    let near = v.near(cash.into(), 2.0).min(u64::MAX.into()) as u64;
    let amount = v.pick(&[near, cash, 1]);
    v.line("surplus_credit", &[amount, live, principal, cash], || {
        let holders = market.credit_hlp_terminal_surplus(MarketAsset::Base, MarketAsset::Quote, amount)?;
        let ledger = &market.quote_side.fees.ledger;
        require!(ledger.credited == u128::from(holders), ErrorCode::BrokenInvariant);
        require!(
            market.quote_side.reserves.cash_reserve == cash - ledger.protocol_pending,
            ErrorCode::BrokenInvariant
        );
        Ok(vec![holders.to_string(), ledger.protocol_pending.to_string()])
    });
}

/// A vault's yield checkpoints, with receipts minted and burned between them.
fn checkpoints(v: &mut Vectors) {
    let mut vault = HlpVault {
        srlp_shares: v.small(62),
        hlp_supply: v.small(62),
        fee_slot: 5,
        fee_slot_supply: v.small(62),
        base_swap_fee_checkpoint_q64: v.int(80),
        base_swap_fee_remainder_q64: v.small(64),
        unallocated_base_swap_fee_amount: v.small(40),
        base_swap_fee_growth_index_q64: v.int(80),
        ..HlpVault::default()
    };
    vault.base_swap_fee_growth_remainder_scaled = v.small(62) % vault.hlp_supply.max(1);
    let mut slot = 5;
    for _ in 0..4 {
        let global = vault.base_swap_fee_checkpoint_q64 + v.int(70);
        slot += v.pick(&[0, 0, 1]);
        let state = |vault: &HlpVault| {
            [
                vault.srlp_shares.into(),
                vault.hlp_supply.into(),
                vault.fee_slot.into(),
                vault.fee_slot_supply.into(),
                vault.base_swap_fee_checkpoint_q64,
                vault.base_swap_fee_remainder_q64.into(),
                vault.unallocated_base_swap_fee_amount.into(),
                vault.base_swap_fee_growth_index_q64,
                u128::from(vault.base_swap_fee_growth_remainder_scaled),
            ]
        };
        let input = [&state(&vault)[..], &[global, slot.into()]].concat();
        let accepted = v.line("vault_checkpoint", &input, || {
            let eligible = vault.fee_srlp_shares(slot)?;
            vault.checkpoint_yield_from_srlp_shares([global, 0], eligible, slot)?;
            let after = state(&vault);
            Ok([u128::from(eligible)]
                .into_iter()
                .chain(after[2..].iter().copied())
                .map(|x| x.to_string())
                .collect())
        });
        if !accepted {
            return;
        }
        // Receipts change only after a checkpoint.
        let (receipts, shares) = (
            v.near(vault.hlp_supply.into(), 1.0) as u64,
            v.near(vault.srlp_shares.into(), 1.0) as u64,
        );
        if v.rng.gen_bool(0.5) {
            (vault.hlp_supply, vault.srlp_shares) = (receipts, shares);
        }
    }
}
