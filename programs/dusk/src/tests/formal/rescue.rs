use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::rescue -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn rescue() {
    let mut v = Vectors::new("rescue");
    transfer_fees(&mut v);
    bonuses(&mut v);
    rescues(&mut v);
    let stats = SETTLE_STATS.lock().unwrap();
    eprintln!(
        "rescue_settled: {} settled; {} without a replayable end state; {} with the point moved before settle; \
         {} with a curve reserve off the plan, by at most {} atoms; {} with the point shrunk; {} with the spot \
         moved, by at most {} (e18); at a shrunk point at most {} from a fresh fit",
        stats[7], stats[0], stats[1], stats[2], stats[3], stats[4], stats[5], stats[6], stats[8]
    );
}

/// A fee now and an announced one, with their rates and maximum fees.
fn fees(v: &mut Vectors, top: u16) -> (LeverageCollateralFee, Vec<u128>) {
    let mut one = || {
        let (rate, most) = (v.rng.gen_range(0..=top), v.small(64));
        let (rate, most) = v.pick(&[
            (0, 0),
            (0, most),
            (rate, most),
            (rate, u64::MAX),
            (rate / 50, most),
            (top, most),
        ]);
        let fee = spl_token_2022::extension::transfer_fee::TransferFee {
            epoch: 0.into(),
            maximum_fee: most.into(),
            transfer_fee_basis_points: rate.into(),
        };
        (Some(fee), [u128::from(rate), most.into()])
    };
    let ((effective, first), (pending, second)) = (one(), one());
    let fees = LeverageCollateralFee::new(effective).with_pending(pending);
    (fees, [first, second].concat())
}

fn transfer_fees(v: &mut Vectors) {
    for _ in 0..4_000 * v.scale {
        let (fees, input) = fees(v, 10_000);
        let amount = v.small(64);
        let input: Vec<u128> = input.into_iter().chain([amount.into()]).collect();
        v.line("fee_credit", &input, || {
            Ok(vec![
                fees.unwind_credit(amount)?.to_string(),
                fees.haircut_bps().to_string(),
            ])
        });
        v.line("fee_gross", &input, || {
            let gross = fees.effective_gross_for_credit(amount)?;
            Ok([gross, fees.inverse_fee(amount)?, fees.gross_for_credit(amount)?]
                .map(|x| x.to_string())
                .to_vec())
        });
    }
}

fn bonuses(v: &mut Vectors) {
    for _ in 0..6_000 * v.scale {
        let claim = v.small(63);
        let debt = v.near(claim.into(), 0.1) as u64;
        let gap = debt.saturating_sub(claim);
        let exempt = v.near(u128::from(gap / 3), 1.0) as u64;
        let exempt = v.pick(&[0, 0, exempt]);
        let input = v.near(gap.into(), 1.0) as u64;
        let (equity, num, den) = (v.small(64), v.small(62), v.small(62));
        let den = v.pick(&[den, num]);
        vector!(v, "recovery", [debt, claim, exempt, input, equity, num, den],
            recovery::quote_hlp_recovery(debt, claim, exempt, input, equity, num, den)? =>
            q => [q.funding_gap, q.matched_input, q.bonus_output, u64::from(q.discount_bps), u64::from(q.critical)]);
    }
}

fn rescues(v: &mut Vectors) {
    for _ in 0..150 * v.scale {
        let amplification = v.pick(&[1, 4, 10, 40]);
        let funding = v.rng.gen_range(1..=15_000);
        // Close to insolvency the vault can't afford the whole discount.
        let brink = v.rng.gen_range(9_500..=10_000);
        let funding = v.pick(&[funding, funding / 20 + 1, funding / 200 + 1, brink, brink]);
        let vault = v.rng.gen_range(1_000_000_000..=300_000_000_000);
        let markup = v.pick(&[0, 500, 3_000]);
        let either = v.pick(&[MarketAsset::Base, MarketAsset::Quote]);
        let (mut market, target) = match v.rng.gen_range(0..5) {
            0 | 1 => (
                market_for_flash_with_markup(amplification, either, funding, markup),
                either,
            ),
            2 => (
                shaped_rescue_market(amplification, 0, vault, funding),
                MarketAsset::Base,
            ),
            3 => (frozen_shaped(amplification, 0, vault, funding), MarketAsset::Base),
            _ => (
                frozen_quote_vault_market(amplification, vault, funding),
                MarketAsset::Quote,
            ),
        };
        let borrowed = target.opposite();
        if v.rng.gen_bool(0.6) {
            let input = v.pick(&[MarketAsset::Base, MarketAsset::Quote]);
            let amount = v.pick(&[1_000_000, 300_000_000, 3_000_000_000, 60_000_000_000]);
            let _ = try_rescue_trade(&mut market, input, amount, 1);
            if market.hlp_frozen(target) && v.rng.gen() {
                // At the new price the frozen vault's claim can exceed its debt.
                pin_emas_to_spot(&mut market);
            } else {
                // The trade closed the gap of a hedged vault; interest opens it again.
                match borrowed {
                    MarketAsset::Base => market.debt.base_borrow_index_nad += u128::from(NAD) * funding / 10_000,
                    MarketAsset::Quote => market.debt.quote_borrow_index_nad += u128::from(NAD) * funding / 10_000,
                }
                market.recognize_interest(borrowed).unwrap();
            }
        }
        if v.rng.gen_bool(0.2) {
            drain(&mut market, borrowed, v.small(30));
        }
        if v.rng.gen_bool(0.2) {
            let exempt = v.small(34);
            match target {
                MarketAsset::Base => market.base_hlp_vault.write_off_recovery_exempt = exempt,
                MarketAsset::Quote => market.quote_hlp_vault.write_off_recovery_exempt = exempt,
            }
        }
        for _ in 0..6 {
            let (own, own_input) = fees(v, 500);
            let (other, other_input) = fees(v, 500);
            rescue_line(v, &market, target, (own, &own_input), (other, &other_input[..2]));
        }
        let none = LeverageCollateralFee::default();
        let (fee, terms) = fees(v, 500);
        let (fee, terms) = v.pick(&[(none, [0; 4]), (none, [0; 4]), (fee, terms.try_into().unwrap())]);
        settle_line(v, market, target, fee, terms);
    }
}

/// Lends the cash of a side without public debt until about `left` atoms remain.
fn drain(market: &mut Market, asset: MarketAsset, left: u64) {
    let index = market.debt.borrow_index(asset);
    let shares = Debt::debt_to_shares(market.side(asset).reserves.cash_reserve - left, index).unwrap() - 1;
    let lent = Debt::shares_to_debt(shares, index).unwrap() as u64;
    market.side_mut(asset).reserves.cash_reserve -= lent;
    let (total, principal) = match asset {
        MarketAsset::Base => (
            &mut market.debt.fixed_base_shares,
            &mut market.debt.fixed_base_principal,
        ),
        MarketAsset::Quote => (
            &mut market.debt.fixed_quote_shares,
            &mut market.debt.fixed_quote_principal,
        ),
    };
    assert_eq!((*total, *principal), (0, 0));
    (*total, *principal) = (shares, lent);
    market.assert_market_invariants().unwrap();
}

/// What the settlement lines met, printed after the run: lines without a
/// replayable end state, points moved before settle, curve reserves off the
/// plan and by how much, points shrunk, spot moves and their largest size,
/// lines settled, and the largest spot move from a fresh fit at a shrunk point.
static SETTLE_STATS: std::sync::Mutex<[u128; 9]> = std::sync::Mutex::new([0; 9]);

fn settle_stat(index: usize, value: u128, max: bool) {
    let mut stats = SETTLE_STATS.lock().unwrap();
    stats[index] = if max {
        stats[index].max(value)
    } else {
        stats[index] + value
    };
}

/// A field of a value's `Debug` text: the rebuild plan keeps its fields private.
fn debug_field(text: &str, name: &str) -> u128 {
    let key = format!(" {name}: ");
    let at = text.find(&key).unwrap_or_else(|| panic!("no {name} in {text}")) + key.len();
    text[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap()
}

/// Risk and fee observations at begin, before the optional intervening trade.
/// No value returned by price_hlp_flash_recovery goes into the model input.
fn begin_observations(m: &Market, target: MarketAsset, terms: [u128; 4]) -> Result<Vec<u128>> {
    let borrowed = target.opposite();
    let vault = match target {
        MarketAsset::Base => m.base_hlp_vault,
        MarketAsset::Quote => m.quote_hlp_vault,
    };
    let risk = m.current_risk_at_slot(m.amm.last_observation_slot)?;
    let spot = m.current_concentrated_spot_prices_e18()?.unwrap();
    let (reference, live) = match target {
        MarketAsset::Base => (risk.base_price_ema_e18, spot.base_e18),
        MarketAsset::Quote => (risk.quote_price_ema_e18, spot.quote_e18),
    };
    let (claim, opposite) = m.hlp_flash_claims_nad(target, &risk)?;
    let side = m.side(borrowed);
    let mut inputs = vec![
        claim,
        opposite,
        vault.debt_shares,
        m.debt.borrow_index(borrowed),
        vault.write_off_recovery_exempt.into(),
        engine::hlp_rounding_atoms(m, borrowed)?.into(),
        engine::hlp_full_underlying_amount(m, target, borrowed)?.into(),
        m.hlp_frozen(target).into(),
        m.normalize_amount(1, m.side(target).asset_decimals)?,
        m.normalize_amount(1, side.asset_decimals)?,
        reference,
        live,
        side.reserves.cash_reserve.into(),
    ];
    let debt = Debt::shares_to_debt(vault.debt_shares, m.debt.borrow_index(borrowed))?;
    let interest = u64::try_from(debt).unwrap().saturating_sub(vault.debt_principal);
    inputs.push(side.fees.ledger.protocol_share(interest)?.into());
    inputs.extend(terms);
    Ok(inputs)
}

/// A partial rescue from its quote to its settlement, sometimes with a swap in
/// between, as `begin_hlp_flash` and `settle_hlp_flash` run it.
fn settle_line(v: &mut Vectors, mut market: Market, target: MarketAsset, fee: LeverageCollateralFee, terms: [u128; 4]) {
    let assets = [MarketAsset::Base, MarketAsset::Quote];
    let borrowed = target.opposite();
    let slot = market.amm.last_observation_slot;
    // Begin prices the rescue once and keeps both answers: the quote, and the
    // equity the vault resumes with (`HlpFlashSession::resumed_equity_nad`).
    let Ok((quote, resumed)) = market.price_hlp_flash_recovery(target, fee, fee) else {
        return;
    };
    if quote.full {
        return;
    }
    let mut input = begin_observations(&market, target, terms).unwrap();
    if market.begin_hlp_flash_recovery(quote).is_err() {
        return;
    }
    if v.rng.gen_bool(0.4) {
        let (input, amount) = (v.pick(&assets), v.pick(&[1_000_000, 300_000_000, 30_000_000_000]));
        let _ = try_rescue_trade(&mut market, input, amount, slot);
    }
    // Settle's own steps up to the rebuild, on a copy: the end state it passes
    // to `prepare_concentrated_hlp_transition_from_end`, and the plan.
    let mut replay = market.clone();
    let replayed = (|| -> Result<_> {
        let m = &mut replay;
        let to_signed = |value: u128| i128::try_from(value).map_err(|_| error!(ErrorCode::MarketMathOverflow));
        m.checkpoint_hlp_yield_from_srlp(MarketAsset::Base)?;
        m.checkpoint_hlp_yield_from_srlp(MarketAsset::Quote)?;
        let pre = m.ordinary_curve_point_nad()?;
        if m.hlp_frozen(target) {
            m.clear_frozen_hlp(target)?;
            m.preserve_hlp_pricing_point(pre)?;
        }
        let end_price = engine::current_hlp_curve_prices(m)?.base_in_quote_e18();
        let mut end = m.integrated_curve_state_nad()?;
        require!(resumed > 0, ErrorCode::Undercollateralized);
        let removed = m.normalize_amount(u128::from(quote.collateral_debit), m.side(target).asset_decimals)?;
        let payment = m.normalize_amount(u128::from(quote.reserve_credit), m.side(borrowed).asset_decimals)?;
        let (vault_equity, target_book, borrowed_book) = match target {
            MarketAsset::Base => (
                &mut end.base_hlp_equity,
                &mut end.ordinary_base_book_offset,
                &mut end.ordinary_quote_book_offset,
            ),
            MarketAsset::Quote => (
                &mut end.quote_hlp_equity,
                &mut end.ordinary_quote_book_offset,
                &mut end.ordinary_base_book_offset,
            ),
        };
        let kept = to_signed(*vault_equity)?
            .checked_sub(to_signed(resumed)?)
            .and_then(|kept| kept.checked_sub(to_signed(removed).ok()?))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        *vault_equity = resumed;
        *target_book = target_book.checked_add(kept).ok_or(ErrorCode::MarketMathOverflow)?;
        *borrowed_book = borrowed_book
            .checked_add(to_signed(payment)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        // The reserves settle moves before it builds the plan.
        let reserve = &mut m.side_mut(target).reserves;
        reserve.flash_receivable = reserve
            .flash_receivable
            .checked_sub(quote.collateral_debit)
            .ok_or(ErrorCode::BrokenInvariant)?;
        reserve.live_reserve = reserve
            .live_reserve
            .checked_sub(u128::from(quote.collateral_debit))
            .ok_or(ErrorCode::ReserveUnderflow)?;
        m.side_mut(borrowed).credit_reserve(quote.reserve_credit, true)?;
        match target {
            MarketAsset::Base => m.base_hlp_vault.flash_collateral_debit = 0,
            MarketAsset::Quote => m.quote_hlp_vault.flash_collateral_debit = 0,
        }
        Ok((end, end_price, pre, removed, payment))
    })();
    let Ok((end, end_price, pre, removed, payment)) = replayed else {
        settle_stat(0, 1, false);
        return;
    };
    let Ok(own) = end.ownership_basis() else {
        settle_stat(0, 1, false);
        return;
    };
    let plan = engine::prepare_concentrated_hlp_transition_from_end(&replay, end, false, end_price, 0, 0);
    let frozen = assets.map(|asset| replay.hlp_frozen(asset));
    // Second observation boundary. Read the actual state immediately before settle,
    // since a trade may intervene. The observed mark is an environmental input.
    let held = [market.base_hlp_vault, market.quote_hlp_vault];
    let reserves_before = market.curve_reserves_nad().unwrap();
    input.extend([
        u128::from(target == MarketAsset::Base),
        reserves_before.base,
        reserves_before.quote,
        market.base_side.shares.srlp_supply.into(),
        market.debt.base_borrow_index_nad,
        market.debt.quote_borrow_index_nad,
        end_price,
        market.amm.frozen_hlp_mask.into(),
    ]);
    for (vault, asset) in held.iter().zip([MarketAsset::Quote, MarketAsset::Base]) {
        input.extend([
            vault.srlp_shares.into(),
            vault.debt_shares,
            vault.debt_principal.into(),
            vault.hlp_live_reserve(asset).into(),
            vault.hlp_supply.into(),
            vault.principal_supply().unwrap().into(),
        ]);
    }
    let Ok(book) = end.book_ordinary() else {
        return;
    };

    let before = market.ordinary_curve_point_nad().unwrap();
    if before != pre {
        settle_stat(1, 1, false);
    }
    let spot_before = market.current_concentrated_spot_price_e18().unwrap();
    // Settle ends by fitting the curve afresh at the point it kept, while the
    // cache before it may come from a swap, fitted along that swap's path.
    // The spot of a fresh fit at the point before settle:
    let refit = {
        let mut m = market.clone();
        m.finalize_amm_transition(slot)
            .ok()
            .and_then(|_| m.current_concentrated_spot_price_e18().ok().flatten())
    };
    let quote_begin = quote;
    let written = v.line("rescue_settled_v2", &input, || {
        market.settle_hlp_flash_recovery(quote, resumed, slot)?;
        let plan = format!("{:?}", plan.expect("settle rebuilt a state its replay could not"));
        let field = |name: &str| debug_field(&plan, name);
        let (base, quote) = (market.base_hlp_vault, market.quote_hlp_vault);
        // The replay built the plan settle installed.
        assert_eq!(field("final_base_srlp_shares"), base.srlp_shares.into());
        assert_eq!(field("final_quote_srlp_shares"), quote.srlp_shares.into());
        assert_eq!(field("final_base_debt_shares"), base.debt_shares);
        assert_eq!(field("final_quote_debt_shares"), quote.debt_shares);
        assert!(frozen[0] || field("final_base_debt") == base.debt_principal.into());
        assert!(frozen[1] || field("final_quote_debt") == quote.debt_principal.into());
        // The plan's reserves. Install takes the market's from the live
        // reserve identity, within `MAX_CONCENTRATED_HLP_LIVE_DUST_ATOMS` of
        // the plan's floored reconstruction.
        let reserves = [field("final_base_curve_reserve"), field("final_quote_curve_reserve")];
        let live = assets.map(|asset| u128::from(market.curve_reserve(asset).unwrap()));
        if reserves != live {
            settle_stat(2, 1, false);
            settle_stat(
                3,
                reserves[0].abs_diff(live[0]).max(reserves[1].abs_diff(live[1])),
                true,
            );
        }
        // The rescue moves no price. Settle keeps the point it found, which
        // `within_inventory` only shrinks down its price ray: one coordinate
        // becomes the inventory's and the other `floor(other * limit /
        // coordinate)`. For the point (x, y) before and (x', y') after,
        // x'y - xy' therefore lies in (-y, x).
        let after = market.ordinary_curve_point_nad()?;
        assert!(after.base_reserve <= before.base_reserve && after.quote_reserve <= before.quote_reserve);
        let big = |value: u128| num_bigint::BigInt::from(value);
        let (x, y, x2) = (before.base_reserve, before.quote_reserve, after.base_reserve);
        let cross = big(x2) * big(y) - big(x) * big(after.quote_reserve);
        assert!(
            -big(y) < cross && cross < big(x),
            "the point left its price ray: {before:?} -> {after:?}"
        );
        // The executable spot after settle is a fresh fit's at that point. At
        // the point kept whole it is the fresh fit's spot before, exactly. A
        // shrunk point's ratio moves by |x'y - xy'| / (x x') < max(x, y) /
        // (x x'), and each spot rounds down, so a CPMM spot (that ratio) moves
        // by at most max(x, y) * 1e18 / (x x') + 1 in e18. A concentrated fit
        // is homogeneous in the point up to its own rounding, which is not
        // derived here: the same bound is checked for it.
        let spot_after = market.current_concentrated_spot_price_e18()?.expect("a curve");
        let refit = refit.expect("a fresh fit");
        if after == before {
            assert_eq!(spot_after, refit, "the spot moved at the point kept: {before:?}");
        } else {
            settle_stat(4, 1, false);
            let ray = big(x.max(y)) * big(PRICE_SCALE) / (big(x) * big(x2)) + 1;
            assert!(
                big(spot_after.abs_diff(refit)) <= ray,
                "the spot moved {refit} -> {spot_after} at {before:?} -> {after:?}"
            );
            settle_stat(8, spot_after.abs_diff(refit), true);
        }
        let spot_before = spot_before.expect("a curve");
        if spot_after != spot_before {
            settle_stat(5, 1, false);
            settle_stat(6, spot_after.abs_diff(spot_before), true);
        }
        // The plan's values: a frozen vault keeps its shares and debt.
        let out: [u128; 25] = [
            quote_begin.collateral_debit.into(),
            quote_begin.collateral_credit.into(),
            quote_begin.payment.into(),
            quote_begin.reserve_credit.into(),
            quote_begin.discount_bps.into(),
            quote_begin.reference_equity.into(),
            resumed,
            removed,
            payment,
            end.base_hlp_equity,
            end.quote_hlp_equity,
            book.0,
            book.1,
            own.0,
            own.1,
            base.srlp_shares.into(),
            quote.srlp_shares.into(),
            base.debt_shares,
            field("final_base_debt"),
            quote.debt_shares,
            field("final_quote_debt"),
            field("base_leftover"),
            field("quote_leftover"),
            reserves[0],
            reserves[1],
        ];
        Ok(out.map(|value| value.to_string()).to_vec())
    });
    if written {
        v.installed(&market, None);
    }
    settle_stat(7, u128::from(written), false);
}

fn rescue_line(
    v: &mut Vectors,
    market: &Market,
    target: MarketAsset,
    (own, own_input): (LeverageCollateralFee, &[u128]),
    (other, other_input): (LeverageCollateralFee, &[u128]),
) {
    let borrowed = target.opposite();
    let vault = match target {
        MarketAsset::Base => market.base_hlp_vault,
        MarketAsset::Quote => market.quote_hlp_vault,
    };
    let slot = market.amm.last_observation_slot;
    let risk = market.current_risk_at_slot(slot).unwrap();
    let spot = market.current_concentrated_spot_prices_e18().unwrap().unwrap();
    let (reference, live) = match target {
        MarketAsset::Base => (risk.base_price_ema_e18, spot.base_e18),
        MarketAsset::Quote => (risk.quote_price_ema_e18, spot.quote_e18),
    };
    let debt = Debt::shares_to_debt(vault.debt_shares, market.debt.borrow_index(borrowed)).unwrap() as u64;
    let opposite = engine::hlp_full_underlying_amount(market, target, borrowed).unwrap();
    let claim = engine::hlp_full_underlying_amount(market, target, target).unwrap();
    let Ok((own_nad, borrowed_nad)) = market.hlp_flash_claims_nad(target, &risk) else {
        return;
    };
    let Ok(value) = market.hlp_ema_collateral_value_in_borrowed(target, claim, opposite, Some(slot)) else {
        return;
    };
    let atom = fixture_atoms_nad(market, 1);
    // The part of a gap rounding alone opens: it opens no rescue and earns no discount.
    let rounding = engine::hlp_rounding_atoms(market, borrowed).unwrap();
    let result = || market.price_hlp_flash_recovery(target, own, other);
    if value <= debt {
        let received = own.unwind_credit(claim).unwrap();
        let point_opposite = market.denormalize_amount_floor(borrowed_nad, 6).unwrap();
        let mut input: Vec<u128> = vec![received.into(), atom, atom, reference, own_nad, point_opposite.into()];
        input.extend([
            u128::from(debt),
            vault.write_off_recovery_exempt.into(),
            rounding.into(),
        ]);
        input.extend(other_input);
        v.line("rescue_terminal", &input, || {
            let (quote, equity) = result()?;
            assert!(quote.full && equity == 0);
            Ok([quote.reserve_credit, quote.payment, quote.discount_bps.into()]
                .map(|x| x.to_string())
                .to_vec())
        });
        return;
    }
    let side = market.side(borrowed);
    let interest = debt.saturating_sub(vault.debt_principal);
    let least = side
        .fees
        .ledger
        .protocol_share(interest)
        .unwrap()
        .saturating_sub(side.reserves.cash_reserve);
    let least = least.max(market.hlp_frozen(target).into());
    let mut input: Vec<u128> = vec![
        own_nad,
        borrowed_nad,
        debt.into(),
        vault.write_off_recovery_exempt.into(),
        rounding.into(),
        opposite.into(),
        market.hlp_frozen(target).into(),
    ];
    input.extend([atom, atom, reference, reference.max(live), least.into()]);
    input.extend(own_input.iter().chain(other_input));
    // Supply the raw EMA observations, never the program's band decision.
    input.extend([
        u128::from(matches!(target, MarketAsset::Quote)),
        risk.base_price_ema_e18,
        risk.quote_price_ema_e18,
        risk.directional_base_price_ema_e18,
        risk.directional_quote_price_ema_e18,
    ]);
    v.line("rescue_v2", &input, || {
        let (quote, equity) = result()?;
        assert!(!quote.full);
        let amounts = [
            quote.collateral_debit,
            quote.collateral_credit,
            quote.payment,
            quote.reserve_credit,
            quote.discount_bps.into(),
            quote.reference_equity,
        ];
        let amounts = amounts.into_iter().map(u128::from).chain([equity]);
        Ok(amounts.map(|x| x.to_string()).collect())
    });
}
