// The two explicit historical capture passes reproduce the pre-correction
// books. Normal tests and full transition replays use the integrated path.
fn historical_capture() -> bool {
    matches!(std::env::var("DUSK_FV_HEDGE").as_deref(), Ok("1" | "2")) && std::env::var_os("DUSK_VECTOR_DIR").is_some()
}

impl Installed {
    #[inline(never)]
    fn apply(&self, m: &mut Market, joint: bool, trial: Option<[u64; 2]>) -> Result<[Leg; 2]> {
        let proposed = if let Some(debt) = trial {
            [
                self.exchange(m, 0, norm(m, ASSETS[1], debt[0])?)?,
                self.exchange(m, 1, norm(m, ASSETS[0], debt[1])?)?,
            ]
        } else {
            [self.leg(m, 0, joint)?, self.leg(m, 1, joint)?]
        };
        let mut total = u128::from(self.supply);
        let point = m.ordinary_curve_point_nad()?;
        for (i, t) in ASSETS.into_iter().enumerate() {
            if m.hlp_frozen(t) {
                continue;
            }
            let old = self.prior[i];
            let new = proposed[i];
            total = plus(minus(total, old.held.into())?, new.held.into())?;
            let borrowed = &mut m.side_mut(t.opposite()).reserves;
            borrowed.live_reserve = plus(
                minus(borrowed.live_reserve, old.principal.into())?,
                new.principal.into(),
            )?;
            let position = match t {
                MarketAsset::Base => &mut m.base_hlp_vault,
                MarketAsset::Quote => &mut m.quote_hlp_vault,
            };
            position.srlp_shares = new.held;
            position.debt_principal = new.principal;
            position.debt_shares = new.debt_shares;
            match t {
                MarketAsset::Base => position.quote_hlp_live_reserve = new.principal,
                MarketAsset::Quote => position.base_hlp_live_reserve = new.principal,
            }
            if new.credit > 0 {
                let (live, due) = position.split_hlp_leftover(new.credit)?;
                m.hold_hlp_leftover(t, live)?;
                m.side_mut(t).pay_hlp_forfeiture(due)?;
            }
        }
        m.base_side.shares.srlp_supply = narrow(total)?;
        m.quote_side.shares.srlp_supply = narrow(total)?;
        m.preserve_hlp_pricing_point(point)?;
        m.checkpoint_amm_neutral_inventory_raw(m.last_update_slot, None)?;
        Ok(proposed)
    }
}

// Compare both methods on independent copies of exactly the same finalized book.
pub(crate) fn observe_hedge(m: &Market, trial: Option<[u64; 2]>) -> Result<Option<(String, String)>> {
    let price = current_hlp_curve_prices(m)?;
    let pending = [residual(m, ASSETS[0], price)?, residual(m, ASSETS[1], price)?];
    if !pending[0] && !pending[1] {
        return Ok(None);
    }
    let model = Installed::from_ledger(m, price, pending)?;
    let integrated = integrated_record(m)?;
    for joint in [true, false] {
        let mut after = m.clone();
        let proposed = model.apply(&mut after, joint, trial)?;
        after.publish_hlp_leftovers()?;
        let post = current_hlp_curve_prices(&after)?;
        if residual(&after, ASSETS[0], post)? || residual(&after, ASSETS[1], post)? {
            if trial.is_some() {
                return Ok(Some((String::from("unsettled"), integrated)));
            }
            continue;
        }
        let method = if trial.is_some() { 2 } else { u8::from(joint) };
        let original = snapshot(m, &after, method, proposed.map(|leg| leg.credit))?;
        return Ok(Some((original, integrated)));
    }
    Ok(Some((String::from("unsettled"), integrated)))
}

fn integrated_record(m: &Market) -> Result<String> {
    let neutral = |t| {
        let v = vault(m, t);
        concentrated_hlp_receipt(
            t,
            v.srlp_shares,
            v.srlp_shares,
            v.debt_principal,
            v.debt_principal,
            0,
            v.last_nav_nad,
            m.base_side.shares.srlp_supply,
        )
    };
    let mut after = m.clone();
    let mut base = neutral(ASSETS[0])?;
    let mut quote = neutral(ASSETS[1])?;
    let Some(spot) = after.match_settled_book(m.last_update_slot, None, &mut base, &mut quote)? else {
        return Ok(String::from("unchanged"));
    };
    let actual = after.current_concentrated_spot_prices_e18()?.unwrap();
    assert_eq!((spot.base_e18, spot.quote_e18), (actual.base_e18, actual.quote_e18));
    let mut credits = [0; 2];
    for (i, r) in [base, quote].iter().enumerate() {
        let t = ASSETS[i];
        let (old, new) = (vault(m, t), vault(&after, t));
        assert_eq!(
            i128::from(new.srlp_shares) - i128::from(old.srlp_shares),
            i128::from(r.srlp_mint_amount) - i128::from(r.srlp_burn_amount)
        );
        assert_eq!(
            i128::from(new.debt_principal) - i128::from(old.debt_principal),
            r.debt_delta
        );
        assert_eq!(r.current_swap_fee_eligible_srlp_shares, old.srlp_shares);
        credits[i] = narrow(minus(
            after.side(t).fees.ledger.credited,
            m.side(t).fees.ledger.credited,
        )?)?;
    }
    snapshot(m, &after, 3, credits)
}

fn snapshot(m: &Market, after: &Market, method: u8, credit: [u64; 2]) -> Result<String> {
    let price = current_hlp_curve_prices(m)?;
    let post = current_hlp_curve_prices(after)?;
    let before = m.ordinary_curve_point_nad()?;
    let pt = after.ordinary_curve_point_nad()?;
    let inventory = after.ordinary_inventory_point_nad()?;
    let originally_valid = m.assert_market_invariants().is_ok();
    let final_valid = after.assert_market_invariants().is_ok();
    let mut record = format!(
        "{} {} {} {} {} {} {} {} {} {}",
        method,
        price.base_in_quote_e18(),
        post.base_in_quote_e18(),
        before.base_reserve,
        before.quote_reserve,
        pt.base_reserve,
        pt.quote_reserve,
        u8::from(originally_valid),
        u8::from(final_valid),
        after.base_side.shares.srlp_supply
    );
    for (i, t) in ASSETS.into_iter().enumerate() {
        let v = vault(after, t);
        let side = after.side(t);
        record.push_str(&format!(
            " {} {} {} {} {} {} {} {} {}",
            v.srlp_shares,
            v.debt_shares,
            v.debt_principal,
            credit[i],
            after.curve_reserve(t)?,
            side.reserves.cash_reserve,
            side.reserves.live_reserve,
            side.fees.ledger.credited,
            side.fees.ledger.protocol_pending
        ));
    }
    record.push_str(&format!(
        " {} {} {} {}",
        inventory.base_reserve,
        inventory.quote_reserve,
        u8::from(m.hlp_residual_pending()?),
        u8::from(after.hlp_residual_pending()?)
    ));

    Ok(record)
}

impl Market {
    #[inline(never)]
    pub(crate) fn complete_installed_hedge(
        &mut self,
        slot: u64,
        refill: Option<SpotPrices>,
        base: &mut HlpRebalanceReceipt,
        quote: &mut HlpRebalanceReceipt,
    ) -> Result<Option<SpotPrices>> {
        if historical_capture() {
            return Ok(None);
        }
        self.match_settled_book(slot, refill, base, quote)
    }
}
