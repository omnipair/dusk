// Experimental paired settlement for signed inventory. The two sales
// release the same asset. Only their sum leaves the reserve on flash begin.
// No other Dusk operation can interleave on the staged market.
use crate::state::Risk;
use crate::transitions::liquidity::HlpFlashQuote;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    Ineligible,
    NoBuyer,
    Payment,
    Receipt,
    Ordinary(u128),
}

type Trial<T> = std::result::Result<T, Skip>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Terms {
    i: usize,      // the short vault and token sold
    cost: u64,     // short vault's target tokens spent to repay its debt
    debt: u64,     // opposite tokens the buyer supplies to that vault
    surplus: u64,  // other vault's inventory of token i
    proceeds: u64, // other vault's target tokens bought with its surplus
    discount: u64,
}

impl Terms {
    fn delivered(self) -> u64 {
        self.cost.checked_add(self.surplus).unwrap()
    }
    fn due(self) -> u64 {
        self.debt.checked_add(self.proceeds).unwrap()
    }
}

fn in_opposite(p: u128, i: usize) -> u128 {
    if i == 0 {
        p
    } else {
        PRICE_SCALE * PRICE_SCALE / p
    }
}

// Feed actual slot gaps and the already observed model price into the
// native EMA. Never use the next historical trade's price as a buyer.
fn observe(path: &Inventory, last: Risk, slot: u64) -> Risk {
    let c = path.curve();
    let mut config = path.market.config.clone();
    config.ema_half_life_ms = crate::constants::DEFAULT_EMA_HALF_LIFE_MS;
    config.directional_ema_half_life_ms = config.ema_half_life_ms;
    last.refreshed(c.mark(), in_opposite(c.mark(), 1), c.scale, &config, slot)
        .unwrap()
}

// Both balance transfers and both hLP changes must succeed together. A
// failed or dropped session cannot leave a receivable or change either LP.
struct Session<'a> {
    live: &'a mut Inventory,
    staged: Inventory,
    terms: Terms,
}

impl Inventory {
    fn begin_pair(&mut self, risk: Risk, cap: u64, min_edge: u64, round_up: bool) -> Trial<Session<'_>> {
        assert!(min_edge <= BPS);
        self.check_books();
        let i = self.open_side();
        let o = 1 - i;
        let a = ASSETS[i];
        let debt = atoms(-self.position[i][o]);
        let surplus = atoms(self.position[o][i]);
        if debt == 0
            || surplus == 0
            || self.market.hlp_flash_open()
            || self.market.curve_wiped()
            || ASSETS.iter().any(|&asset| self.market.hlp_frozen(asset))
        {
            return Err(Skip::Ineligible);
        }
        let mut staged = self.clone();
        let m = &mut staged.market;
        // Fee eligibility and debt indexes remain fixed for comparability.
        // The price EMA has its own historical clock, already advanced.
        m.last_update_slot = SLOT;
        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        m.risk = Risk {
            last_snapshot_slot: SLOT,
            ..risk
        };
        let (native, _) = match m.price_hlp_flash_recovery(a, Default::default(), Default::default()) {
            Ok(v) => v,
            Err(e)
                if e == crate::errors::ErrorCode::HlpNotLiquidatable.into()
                    || e == crate::errors::ErrorCode::HlpSettlementUnavailable.into()
                    || e == crate::errors::ErrorCode::Undercollateralized.into() =>
            {
                return Err(Skip::Ineligible)
            }
            Err(e) => panic!("unexpected flash quote failure {e:?}"),
        };
        if native.full || native.reserve_credit.abs_diff(debt) > 8 {
            return Err(Skip::Ineligible);
        }
        // Price both legs at the same conservative floor. Preserve the
        // native eligibility check and affordable discount ceiling. The
        // explicit open book is the additional price guard for this route.
        let discount = u64::from(native.discount_bps).min(cap);
        let live = in_opposite(self.curve().mark(), i);
        let reference = if i == 0 {
            risk.base_price_ema_e18
        } else {
            risk.quote_price_ema_e18
        };
        let floor = live.max(reference).max(in_opposite(spot(m), i));
        let rate = (floor * u128::from(BPS - discount)).div_ceil(u128::from(BPS));
        let cost = u64::try_from(u128::from(debt) * PRICE_SCALE / rate)
            .unwrap()
            .min(native.collateral_debit)
            .saturating_sub(u64::from(round_up));
        let proceeds = u64::try_from((u128::from(surplus) * rate).div_ceil(PRICE_SCALE)).unwrap() + u64::from(round_up);
        let terms = Terms {
            i,
            cost,
            debt,
            surplus,
            proceeds,
            discount,
        };
        if cost == 0 || cost >= atoms(self.position[i][i]) || terms.delivered() > m.side(a).reserves.cash_reserve {
            return Err(Skip::Ineligible);
        }
        // One modeled off-pool buyer must be willing to take the entire
        // ticket after rounding. No sale back into Dusk during the flash.
        if u128::from(terms.due()) * PRICE_SCALE * u128::from(BPS)
            > u128::from(terms.delivered()) * live * u128::from(BPS - min_edge)
        {
            return Err(Skip::NoBuyer);
        }
        // Both legs have zero token transfer fees in this fixture. Use
        // the actual flash receivable and target lock for the full debit.
        let joint = HlpFlashQuote {
            collateral_debit: terms.delivered(),
            collateral_credit: terms.delivered(),
            reserve_credit: terms.due(),
            payment: terms.due(),
            discount_bps: discount as u16,
            ..native
        };
        m.begin_hlp_flash_recovery(joint).unwrap();
        staged.held[i] -= terms.delivered();
        assert!(m.hlp_flash_open());
        m.assert_virtual_reserve_invariant(a).unwrap();
        require_reserve_custody(staged.held[i], m.side(a)).unwrap();
        Ok(Session {
            live: self,
            staged,
            terms,
        })
    }
}

impl Session<'_> {
    // The simulation receives the measured net credit of an external
    // transfer. Uncredited payment cannot clear the flash receivable.
    fn settle(mut self, received: u64) -> Trial<Terms> {
        let q = self.terms;
        let i = q.i;
        let o = 1 - i;
        let a = ASSETS[i];
        if received != q.due() {
            return Err(Skip::Payment);
        }
        let next = &mut self.staged;
        let m = &mut next.market;
        let vault = if i == 0 {
            &mut m.base_hlp_vault
        } else {
            &mut m.quote_hlp_vault
        };
        if vault.flash_collateral_debit != q.delivered() || m.side(a).reserves.flash_receivable != q.delivered() {
            return Err(Skip::Receipt);
        }
        m.checkpoint_hlp_yield_from_srlp(Base).unwrap();
        m.checkpoint_hlp_yield_from_srlp(Quote).unwrap();
        let reserve = &mut m.side_mut(a).reserves;
        reserve.flash_receivable = 0;
        if i == 0 {
            m.base_hlp_vault.flash_collateral_debit = 0;
        } else {
            m.quote_hlp_vault.flash_collateral_debit = 0;
        }
        m.side_mut(a).debit_reserve(q.delivered(), false).unwrap();
        m.side_mut(ASSETS[o]).credit_reserve(received, true).unwrap();
        next.held[o] += received;
        next.position[i][i] -= i128::from(q.cost);
        next.position[i][o] += i128::from(q.debt);
        next.position[o][i] -= i128::from(q.surplus);
        next.position[o][o] += i128::from(q.proceeds);
        assert_eq!((next.position[i][o], next.position[o][i]), (0, 0));
        assert_eq!(next.held[i] + q.delivered(), self.live.held[i]);
        assert_eq!(next.held[o], self.live.held[o] + q.due());
        for asset in ASSETS {
            m.assert_virtual_reserve_invariant(asset).unwrap();
        }
        // Rebuild both vaults from the funded endpoint with the original
        // ordinary quantities. Never use the one-vault offset adjustment.
        next.settle_target(&mut ownership_hedge::Totals::default());
        let m = &next.market;
        assert!(!m.hlp_flash_open());
        assert_eq!(next.ordinary, self.live.ordinary);
        assert_eq!(next.curve().mark(), self.live.curve().mark());
        let book = m.ordinary_book().unwrap().unwrap();
        assert_eq!(book.owners, RESERVE);
        let missing = [book.base_nad, book.quote_nad]
            .into_iter()
            .enumerate()
            .map(|(j, amount)| (u128::from(self.live.ordinary[j]) * ATOM).saturating_sub(amount))
            .max()
            .unwrap();
        if missing > 0 {
            return Err(Skip::Ordinary(missing));
        }
        let burn = m.clone().remove_liquidity(RESERVE / 10).unwrap();
        for j in 0..2 {
            assert!([burn.base_amount_out, burn.quote_amount_out][j] >= self.live.ordinary[j] / 10);
            assert_eq!(ordinary_fees(next, j), ordinary_fees(self.live, j));
            let old = &self.live.market.side(ASSETS[j]).fees;
            let new = &m.side(ASSETS[j]).fees;
            // Rebuilding shares can publish a pre-existing fractional
            // fee remainder. The srLP index may rise only out of it.
            let growth = new
                .swap_fee_growth_index_q64
                .checked_sub(old.swap_fee_growth_index_q64)
                .unwrap();
            assert!(
                growth * u128::from(RESERVE) + u128::from(new.swap_fee_growth_remainder_scaled)
                    <= u128::from(old.swap_fee_growth_remainder_scaled)
            );
            assert!(new.interest_growth_index_q64 >= old.interest_growth_index_q64);
            assert_eq!(new.unallocated_swap_fee_liability, old.unallocated_swap_fee_liability);
            assert_eq!(new.swap_fee_liability, old.swap_fee_liability);
            assert_eq!(new.swap_fee_custody_balance, old.swap_fee_custody_balance);
            assert_eq!(m.side(ASSETS[j]).reserves.flash_receivable, 0);
        }
        *self.live = self.staged;
        Ok(q)
    }
}
