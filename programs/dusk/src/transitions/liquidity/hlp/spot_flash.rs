//! One purchase of the surplus token can also retire the peer's short.
//! No LP shares, debt indexes or priced reserves change hands here.
use super::*;
use crate::transitions::{amm::SpotFills, LeverageCollateralFee};

impl Market {
    /// Quote the remaining inventory against the more protective of the
    /// executable and symmetric EMA prices. The discount is the average of
    /// a linear marginal schedule descending to zero as the position clears.
    #[inline(never)]
    pub(super) fn price_spot_flash(
        &self,
        target: MarketAsset,
        collateral_fee: LeverageCollateralFee,
        payment_fee: LeverageCollateralFee,
    ) -> Result<(HlpFlashQuote, u128)> {
        let pay = target.opposite();
        let risk = self.current_risk_at_slot(self.amm.last_observation_slot)?;
        let ema = risk.base_price_ema_e18;
        let mark = self
            .current_concentrated_spot_price_e18()?
            .ok_or(ErrorCode::InvalidSettlementPrice)?;
        require!(ema > 0 && mark > 0, ErrorCode::InvalidSettlementPrice);
        let price = if target == MarketAsset::Base {
            mark.max(ema)
        } else {
            mark.min(ema)
        };
        let debt = (-self.hlp_funding_limit.spot_position(target).amount(pay)).max(0) as u64;
        let surplus = self.hlp_funding_limit.spot_position(pay).amount(target).max(0) as u64;
        let equivalent = self.spot_convert(pay, debt, price, Rounding::Down)?;
        let size = equivalent.checked_add(surplus).ok_or(ErrorCode::ReserveOverflow)?;
        let mut capital = 0u128;
        for owner in [target, pay] {
            if (owner == target && debt == 0) || (owner == pay && surplus == 0) {
                continue;
            }
            let own = engine::hlp_full_underlying_amount(self, owner, owner)?;
            let value = if owner == target {
                own
            } else {
                self.spot_convert(owner, own, price, Rounding::Up)?
            };
            capital += u128::from(value);
        }
        require!(capital > 0 && size > 0, ErrorCode::HlpNotLiquidatable);
        // 0..5 bp average at 0..1/8 of capital. Opening flow funds up
        // to 5 bp of keeper cost independently in each owner's inventory.
        let discount = (u128::from(size) * 40 / capital).min(5) as u16;
        let denominator = u128::from(BPS_DENOMINATOR);
        let factor = denominator - u128::from(discount);
        let released = u64::try_from(mul_div_u128(equivalent.into(), denominator, factor)?)
            .map_err(|_| ErrorCode::ReserveOverflow)?;
        let payment = self.spot_convert(target, surplus, price, Rounding::Up)?;
        let peer_credit = u64::try_from(mul_div_ceil_u128(payment.into(), factor, denominator)?)
            .map_err(|_| ErrorCode::ReserveOverflow)?;
        let debit = released.checked_add(surplus).ok_or(ErrorCode::ReserveOverflow)?;
        let credit = debt.checked_add(peer_credit).ok_or(ErrorCode::ReserveOverflow)?;
        require!(debit > 0 && credit > 0, ErrorCode::AmountZero);
        require_gte!(
            self.side(target).reserves.cash_reserve,
            debit,
            ErrorCode::InsufficientLiquidity
        );
        if released > 0 {
            let neutral = engine::hlp_full_underlying_amount(self, target, target)?;
            require_gte!(
                self.spot_claim(target, target, neutral)?,
                released,
                ErrorCode::Undercollateralized
            );
        }
        Ok((
            HlpFlashQuote {
                target_asset: target.code(),
                collateral_debit: debit,
                collateral_credit: collateral_fee.unwind_credit(debit)?,
                borrowed_claim: debt,
                payment: payment_fee.effective_gross_for_credit(credit)?,
                reserve_credit: credit,
                discount_bps: discount,
                full: false,
                reference_equity: surplus,
            },
            0,
        ))
    }

    #[inline(never)]
    pub(super) fn settle_spot_flash(
        &mut self,
        target: MarketAsset,
        q: HlpFlashQuote,
    ) -> Result<(HlpRebalanceReceipt, HlpRebalanceReceipt)> {
        let pay = target.opposite();
        let debt = (-self.hlp_funding_limit.spot_position(target).amount(pay)).max(0) as u64;
        let surplus = self.hlp_funding_limit.spot_position(pay).amount(target).max(0) as u64;
        require!(debt > 0 || surplus > 0, ErrorCode::InvalidLiquidationSession);
        require_eq!(debt, q.borrowed_claim, ErrorCode::InvalidLiquidationSession);
        require_eq!(surplus, q.reference_equity, ErrorCode::InvalidLiquidationSession);
        let mut fills = SpotFills::default();
        let i = target.code() as usize;
        fills.input[i] = debt;
        fills.input[1 - i] = q
            .reserve_credit
            .checked_sub(debt)
            .ok_or(ErrorCode::InvalidLiquidationSession)?;
        fills.output[i] = q
            .collateral_debit
            .checked_sub(surplus)
            .ok_or(ErrorCode::InvalidLiquidationSession)?;
        fills.output[1 - i] = surplus;
        // Begin already sent the collateral. Cancel its receivable and
        // credit only the payment that arrived during this transaction.
        let reserve = &mut self.side_mut(target).reserves;
        require_eq!(
            reserve.flash_receivable,
            q.collateral_debit,
            ErrorCode::InvalidLiquidationSession
        );
        reserve.flash_receivable = 0;
        match target {
            MarketAsset::Base => self.base_hlp_vault.flash_collateral_debit = 0,
            MarketAsset::Quote => self.quote_hlp_vault.flash_collateral_debit = 0,
        }
        self.record_spot_fills(pay, fills)?;
        self.apply_spot_cash(pay, i128::from(q.reserve_credit))?;
        self.assert_market_invariants()?;
        Ok((
            HlpRebalanceReceipt {
                target_asset: MarketAsset::Base,
                ..Default::default()
            },
            HlpRebalanceReceipt {
                target_asset: MarketAsset::Quote,
                ..Default::default()
            },
        ))
    }
}
