"""Bounded accounting comparisons for the recorded cases on disposable market clones.
Called only by observe.py on a private copy compiled with cargo test. No changes
to the real handlers or the program used for the reference observations.
"""


def comparisons(src, replace):
    with (src/'lib.rs').open('a', encoding='utf-8') as f:
        f.write("""
#[cfg(test)]
pub(crate) static FV_ALTERNATIVE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(test)]
pub(crate) fn fv_variant() -> u8 { FV_ALTERNATIVE.load(std::sync::atomic::Ordering::Relaxed) }
#[cfg(test)]
pub(crate) fn fv_compare(v:u8) { FV_ALTERNATIVE.store(v,std::sync::atomic::Ordering::Relaxed); }
""")
    term = 'tests/formal/terminal.rs'
    flash = 'transitions/liquidity/hlp/flash_terminal.rs'
    # The comparison tests a stronger postcondition on a clone: exact ledger
    # movement, zero new deficit or loss, and cash coverage of every actual debit.
    replace(flash,'require_gte!(cash, loss.surplus, ErrorCode::InsufficientLiquidity);', '''
        if crate::fv_variant() == 1 {
            require!(wind_down && debt == vault.debt_principal && quote.borrowed_claim > debt
                && held_use.value == 0 && loss.principal_written_off == 0 && loss.interest_canceled == 0,
                ErrorCode::BrokenInvariant);
        } else {
            require_gte!(cash, loss.surplus, ErrorCode::InsufficientLiquidity);
        }''')
    replace(term,'        eprintln!("FV ORIGINAL {:?}",check.as_ref().err());','''
        eprintln!("FV ORIGINAL {:?}",check.as_ref().err());
        let a = market.side(target);
        let b = market.side(borrowed);
        eprintln!("FV PRINCIPAL {} {} {} {} {} {} {} {}",a.fees.ledger.deficit,b.fees.ledger.deficit,
            market.curve_reserve(target).unwrap(),market.curve_reserve(borrowed).unwrap(),
            cohort.srlp_shares,market.base_side.shares.srlp_supply,original.collateral_debit,cohort.hlp_supply);
        for q in [original, quote] {
            let mut shadow = before.clone();
            crate::fv_compare(1);
            let result = shadow.settle_terminal_hlp_flash(q, 0, slot);
            crate::fv_compare(0);
            match result {
                Err(e) => eprintln!("FV ALTCASH_ERR {e:?}"),
                Ok(done) => {
                    let x = shadow.side(target);
                    let y = shadow.side(borrowed);
                    let post = vault(&shadow,target);
                    let avail = b.reserves.cash_reserve + q.reserve_credit;
                    let paid = done.base.protocol_paid + done.quote.protocol_paid;
                    let held = done.surplus;
                    let forfeited = done.loss.surplus-held;
                    let protocol = forfeited.min(avail-paid);
                    eprintln!("FV ALTCASH {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
                        q.reserve_credit,done.loss.surplus,held,paid,protocol,y.reserves.cash_reserve,
                        shadow.assert_market_invariants().is_ok() as u8,
                        shadow.assert_virtual_reserve_invariant(target).is_ok() as u8,
                        shadow.assert_virtual_reserve_invariant(borrowed).is_ok() as u8,
                        (a.fees.ledger.deficit==x.fees.ledger.deficit && b.fees.ledger.deficit==y.fees.ledger.deficit) as u8,
                        (x.reserves.cash_reserve==a.reserves.cash_reserve-original.collateral_debit) as u8,
                        (x.reserves.flash_receivable==a.reserves.flash_receivable) as u8,
                        (y.fees.ledger.credited==b.fees.ledger.credited+held as u128) as u8,
                        (y.fees.ledger.protocol_pending==b.fees.ledger.protocol_pending+protocol+paid) as u8,
                        (post.srlp_shares==0 && post.debt_shares==0 && post.debt_principal==0 &&
                          post.terminal_settled && post.flash_collateral_debit==0) as u8,
                        (done.loss.principal_written_off==0 && done.loss.interest_canceled==0) as u8,
                        (shadow.tranches.junior_reserve_shares==market.tranches.junior_reserve_shares) as u8,
                        (post.held_base_interest==0 && post.held_quote_interest==0) as u8,
                        (x.fees.ledger.credited==a.fees.ledger.credited) as u8,
                        (shadow.base_side.shares.srlp_supply+cohort.srlp_shares==market.base_side.shares.srlp_supply) as u8);
                }
            }
        }''')
    # Capture the designated pre-settlement mark on the inventory path only.
    # Native curve sales continue to use the actual endpoint of their trade.
    # Exercise the same FV-000 loss assertions as the ordinary Rust tests.
    replace('transitions/leverage.rs','mod tests {','pub(super) mod tests {')
    replace('tests/transitions/leverage.rs','mod losses_keep_price {','pub(crate) mod losses_keep_price {')
    replace('tests/transitions/losses_keep_price.rs','mod price_integrity {','pub(crate) mod price_integrity {')
    with (src / 'tests/transitions/price_integrity.rs').open('a', encoding='utf-8') as f:
        f.write("""
pub(crate) fn fv_loss(before: &Market, after: &Market, slot: u64) {
    let bs = view(before);
    let end = view(after);
    assert!(!end.wiped && end.initialized);
    let request = probes(before);
    let pre = quotes(before,slot,&request);
    let post = quotes(after,slot,&request);
    let mut ledger = Ledger::default();
    assert_loss("settlement", &mut ledger, "settlement",before,after,&bs,&end,&request,&pre,&post);
    let [pair,lost,gained,absent] = ledger.probes["settlement"];
    eprintln!("FV PROBES {pair} {lost} {gained} {absent} {} {}",
        (bs.cache==end.cache) as u8,(bs.spot.unwrap().quote_e18==end.spot.unwrap().quote_e18) as u8);
}
""")
    pos = 'tests/formal/positions.rs'
    swap = 'transitions/amm/swap.rs'
    lev = 'transitions/leverage.rs'
    replace('transitions/amm_liquidation.rs','pub(crate) struct PreparedEmergencyLiquidation {',
            '#[derive(Clone)]\npub(crate) struct PreparedEmergencyLiquidation {')
    replace(swap, 'let pricing_before = if inventory.is_some() {', '''
        let captured = if inventory.is_some() && crate::fv_variant() == 2 {
            market.current_concentrated_spot_price_e18()?
        } else {None};
        let pricing_before = if inventory.is_some() {''')
    replace(swap,'market.apply_leverage_socialized_loss(debt_asset, lifecycle, current_slot, pricing_before)?',
            'market.apply_leverage_socialized_loss(debt_asset, lifecycle, current_slot, pricing_before, captured)?')
    replace('tests/support/leverage.rs','current_slot, Some(pricing_point))?', 'current_slot, Some(pricing_point), None)?')
    replace(lev,'pricing_point: Option<crate::transitions::amm::PricingPoint>,',
            'pricing_point: Option<crate::transitions::amm::PricingPoint>, captured: Option<u128>,')
    replace(lev,'''let start_price = self
            .current_concentrated_spot_price_e18()?
            .ok_or(ErrorCode::BrokenInvariant)?;''','''let start_price = match captured {
            Some(mark) => mark,
            None => self.current_concentrated_spot_price_e18()?.ok_or(ErrorCode::BrokenInvariant)?,
        };''')
    # Independent control for the two negative equity observations. Only use
    # the existing freeze operation, never turn negative equity into zero.
    replace(swap,'fresh_transition = prepare_concentrated_hlp_transition_at_current_state(market)?;', '''
            if crate::fv_variant() == 3 { market.freeze_negative_hlp_vaults()?; }
            fresh_transition = prepare_concentrated_hlp_transition_at_current_state(market)?;''')
    replace(pos,'        let settled = market.apply_emergency_liquidation(','''
        if crate::fv_trace() {
            for mode in [2,3] {
                let mut shadow = market.clone();
                let mut p = position.clone();
                let mut alt = prepared.clone();
                let start = market.ordinary_curve_point_nad().unwrap();
                let mark = market.current_concentrated_spot_price_e18().unwrap().unwrap();
                eprintln!("FV ALTBEGIN {mode}");
                crate::fv_compare(mode);
                let result = shadow.apply_emergency_liquidation(&mut p.as_mut(),asset,&mut alt,
                        slot,PROTOCOL_FEE_BPS,ProtocolAuctionSplit::default());
                crate::fv_compare(0);
                match result {
                    Err(e) => eprintln!("FV ALTERROR {mode} {e:?}"),
                    Ok(_) => {
                        crate::transitions::leverage::tests::losses_keep_price::price_integrity::fv_loss(market,&shadow,slot);
                        let saved = shadow.clone();
                        let valid = shadow.assert_market_invariants().is_ok();
                        let payment = shadow.assert_virtual_reserve_invariant(asset).is_ok();
                        let other = shadow.assert_virtual_reserve_invariant(asset.opposite()).is_ok();
                        let end = shadow.ordinary_curve_point_nad().unwrap();
                        let inv = shadow.ordinary_inventory_point_nad().unwrap();
                        let price = shadow.current_concentrated_spot_price_e18().unwrap().unwrap();
                        eprintln!("FV ALTOK {mode} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
                            valid as u8, payment as u8, other as u8, start.base_reserve,start.quote_reserve,
                            end.base_reserve,end.quote_reserve,inv.base_reserve,inv.quote_reserve,mark,price,
                            shadow.amm.frozen_hlp_mask,p.as_ref().shares(asset),p.as_ref().collateral(asset),
                            (saved.base_side.fees.ledger.deficit==market.base_side.fees.ledger.deficit
                              && saved.quote_side.fees.ledger.deficit==market.quote_side.fees.ledger.deficit) as u8,
                            (saved.amm.center_price_e18==market.amm.center_price_e18) as u8,
                            shadow.amm.hlp_funding_base_pricing_offset_nad,shadow.amm.hlp_funding_quote_pricing_offset_nad);
                    }
                }
                eprintln!("FV ALTEND");
            }
        }
        let settled = market.apply_emergency_liquidation(''')
