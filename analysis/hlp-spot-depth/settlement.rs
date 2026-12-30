mod study_settlement {
    use super::*;
    use crate::transitions::{amm::PreparedSwap, liquidity::prepare_concentrated_hlp_transition_from_end};
    use MarketAsset::{Base, Quote};
    pub(super) const R: u128 = 1_000_000_000_000;
    pub(super) const SLOT: u64 = 12;
    pub(super) const ATOM: u128 = 1_000_000; // six mint decimals, twelve market decimals

    pub(super) fn setup(b: u64, q: u64, fee: u64, index: u64) -> Market {
        let mut m = market_with_liquidity(AmmConfig::default());
        m.config.swap_fee_bps = fee as u16;
        for side in [&mut m.base_side, &mut m.quote_side] {
            side.asset_decimals = 6;
            side.reserves.live_reserve = R;
            side.reserves.cash_reserve = R as u64;
            side.shares.srlp_supply = R as u64;
        }
        m.ensure_amm_initialized(SLOT - 1).unwrap();
        m.last_update_slot = SLOT - 1;
        m.debt.base_last_accrual_slot = SLOT;
        m.debt.quote_last_accrual_slot = SLOT;
        for (target, amount) in [(Base, b), (Quote, q)] {
            if amount != 0 {
                m.deposit_single_sided(target, amount, 1).unwrap();
            }
        }
        if index > 0 {
            m.debt.base_borrow_index_nad += NAD as u128 * index as u128 / 10_000;
            m.debt.quote_borrow_index_nad = m.debt.base_borrow_index_nad;
            m.recognize_interest(Base).unwrap();
            m.recognize_interest(Quote).unwrap();
        }
        m.assert_market_invariants().unwrap();
        m
    }

    // Confirm both the on-chain minimum and actual paired token custody
    // after reclassifying fees and any sub-share settlement leftovers.
    pub(super) fn check(m: &Market, balances: [u64; 2]) -> Result<()> {
        m.assert_market_invariants()?;
        for (asset, balance) in [(Base, balances[0]), (Quote, balances[1])] {
            let side = m.side(asset);
            crate::instructions::replay_custody(balance, side)?;
            if balance > 0 {
                assert!(
                    crate::instructions::replay_custody(balance - 1, side).is_err(),
                    "unexplained cash on {asset:?}"
                );
            }
        }
        for vault in [&m.base_hlp_vault, &m.quote_hlp_vault] {
            assert_eq!(vault.residual_exposure, 0);
        }
        Ok(())
    }

    pub(super) fn settle(
        start: &Market,
        prepared: &PreparedSwap,
        balances: [u64; 2],
        amount_out: u64,
        ordinary: [u128; 2],
        vault_deltas: [i128; 2],
    ) -> Result<(Market, u128, [u64; 4])> {
        let asset = prepared.quote.asset_in;
        let state = start.integrated_curve_state_nad()?;
        let [x, y] = ordinary;
        let [db, dq] = vault_deltas;
        let mut market = start.clone();
        let mut swap = prepared.clone();
        let mut end = state;
        end.ordinary_base = x * ATOM;
        end.ordinary_quote = y * ATOM;
        end.base_hlp_equity = end.base_hlp_equity.checked_add_signed(db * ATOM as i128).unwrap();
        end.quote_hlp_equity = end
            .quote_hlp_equity
            .checked_add_signed(dq * ATOM as i128)
            .unwrap();
        let plan =
            prepare_concentrated_hlp_transition_from_end(&market, end, false, PRICE_SCALE * y / x, 0, 0)?;
        let point = plan.final_ordinary_point_nad(&market)?;
        let (cache, geom) =
            market.fit_curve_with(&mut None, point, market.current_curve_center_price_e18()?)?;
        let prices = market.execution_spot_prices_at(&geom, point)?;
        // Submit a hypothetical quote and ownership plan, keeping
        // the real fee, custody, debt and settlement checks intact.
        swap.quote.amount_out = amount_out;
        swap.quote.gross_amount_out = amount_out;
        swap.quote.fee.gross_amount_out = amount_out;
        swap.quote.end_price_e18 = prices.base_e18;
        swap.quote.reserve_end_price_e18 = prices.base_e18;
        swap.quote.reserve_end_quote_price_e18 = prices.quote_e18;
        swap.post_fee_curve_cache = Some(Box::new(cache));
        swap.concentrated_transition = Some(Box::new(plan));
        swap.finalize_state(&mut market, SLOT, 0, ProtocolAuctionSplit::default())?;
        check(&market, balances)?;
        let point_after = market.ordinary_curve_point_nad()?;
        let k = (R * ATOM).pow(2);
        assert!(point_after.base_reserve * point_after.quote_reserve + 3 * ATOM * 2 * R * ATOM >= k);
        let price = market.current_concentrated_spot_price_e18()?.unwrap();
        let mut payouts = [0_u64; 4];
        for (order, pair) in [[asset, asset.opposite()], [asset.opposite(), asset]]
            .iter()
            .enumerate()
        {
            let mut exit = market.clone();
            let mut held = balances;
            for &target in pair {
                let supply = if target == Base {
                    exit.base_hlp_vault.hlp_supply
                } else {
                    exit.quote_hlp_vault.hlp_supply
                };
                if supply == 0 {
                    continue;
                }
                let receipt = exit.withdraw_single_sided(target, supply)?;
                assert_eq!(receipt.interest_paid, 0);
                let i = usize::from(target == Quote);
                held[i] -= receipt.target_amount_out;
                payouts[2 * order + i] = receipt.target_amount_out;
                exit.finalize_amm_transition_and_observe_risk(SLOT)?;
                check(&exit, held)?;
                let after = exit.current_concentrated_spot_price_e18()?.unwrap();
                assert!(
                    after.abs_diff(price) < price / 1_000_000_000,
                    "{price} -> {after}"
                );
            }
        }
        Ok((market, price, payouts))
    }
}
