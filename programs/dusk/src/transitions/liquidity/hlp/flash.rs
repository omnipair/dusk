//! Vault-wide external recovery. The temporary collateral receivable is backed
//! by the same-transaction settlement, never counted as spendable reserve cash.
use super::*;
use crate::transitions::LeverageCollateralFee;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, Debug, InitSpace)]
pub struct HlpFlashQuote {
    pub target_asset: u8,
    pub collateral_debit: u64,
    pub collateral_credit: u64,
    /// Borrowed-token srLP claim frozen when the quote is created. A full
    /// terminal session uses this value even if an interleaved Dusk swap moves
    /// the live pro-rata srLP reserve ratio before settlement.
    pub borrowed_claim: u64,
    /// Spendable atoms required in the session's payment vault; includes the
    /// transfer fee from that vault to the market reserve.
    pub payment: u64,
    pub reserve_credit: u64,
    pub discount_bps: u16,
    pub full: bool,
}

impl Market {
    pub(crate) fn require_hlp_flash_idle(&self, target: MarketAsset) -> Result<()> {
        let vault = match target {
            MarketAsset::Base => &self.base_hlp_vault,
            MarketAsset::Quote => &self.quote_hlp_vault,
        };
        require_eq!(vault.flash_collateral_debit, 0, ErrorCode::LiquidationSessionActive);
        Ok(())
    }

    pub(crate) fn quote_hlp_flash_recovery(
        &self,
        target: MarketAsset,
        collateral_fee: LeverageCollateralFee,
        payment_fee: LeverageCollateralFee,
    ) -> Result<HlpFlashQuote> {
        self.require_hlp_flash_idle(target)?;
        let vault = match target {
            MarketAsset::Base => self.base_hlp_vault,
            MarketAsset::Quote => self.quote_hlp_vault,
        };
        require!(
            vault.hlp_supply > 0 && vault.srlp_shares > 0,
            ErrorCode::HlpNotLiquidatable
        );
        let borrowed = target.opposite();
        let debt = u64::try_from(Debt::shares_to_debt(
            vault.debt_shares,
            self.debt.borrow_index(borrowed),
        )?)
        .map_err(|_| ErrorCode::DebtMathOverflow)?;
        let opposite = engine::hlp_full_underlying_amount(self, target, borrowed)?;
        let target_claim = engine::hlp_full_underlying_amount(self, target, target)?;
        let gap = debt.saturating_sub(opposite);
        // With an interest deficit any vault may be wound down by a full
        // terminal settlement, solvent or not (product decision 2026-11-17).
        let wind_down = self.curve_wiped();
        // A solvent vault need not wait for the native recovery swap's
        // critical-stress boundary. The fixed payment repairs the funding gap
        // while the affordable-discount check below preserves positive NAV.
        require!(
            wind_down || self.hlp_frozen(target) || gap > 0,
            ErrorCode::HlpNotLiquidatable
        );
        let current_slot = self.amm.last_observation_slot;
        let ema_collateral =
            self.hlp_ema_collateral_value_in_borrowed(target, target_claim, opposite, Some(current_slot))?;
        let full = wind_down || ema_collateral <= debt;
        // Reuse the native recovery incentive's health bands. Payment is frozen
        // against the symmetric EMA, independently of the route's execution.
        // A gap an external write-off opened earns no discount, as it earns no
        // swap recovery bonus (DUSK-073, Nemesis N5-AMM-01).
        let discount = if opposite == 0 {
            recovery::HLP_RECOVERY_MAX_DISCOUNT_BPS
        } else {
            (u128::from(gap.saturating_sub(vault.write_off_recovery_exempt))
                * recovery::HLP_RECOVERY_SAFE_DENOMINATOR
                * u128::from(recovery::HLP_RECOVERY_MAX_DISCOUNT_BPS)
                / u128::from(opposite))
            .min(u128::from(recovery::HLP_RECOVERY_MAX_DISCOUNT_BPS)) as u16
        };
        let risk = self.current_risk_at_slot(current_slot)?;
        let reference = match target {
            MarketAsset::Base => risk.base_price_ema_e18,
            MarketAsset::Quote => risk.quote_price_ema_e18,
        };
        require!(reference > 0, ErrorCode::InvalidSettlementPrice);
        if full {
            require_gte!(
                self.side(target).reserves.cash_reserve,
                target_claim,
                ErrorCode::InsufficientLiquidity
            );
            let received = collateral_fee.unwind_credit(target_claim)?;
            let normalized = self.normalize_amount(u128::from(received), self.side(target).asset_decimals)?;
            let fair = Price::value_at(normalized, reference, Rounding::Down)?;
            let discounted = mul_div_u128(
                fair,
                u128::from(BPS_DENOMINATOR - discount),
                u128::from(BPS_DENOMINATOR),
            )?;
            let credit = self.denormalize_amount_ceil(discounted, self.side(borrowed).asset_decimals)?;
            require!(credit > 0, ErrorCode::AmountZero);
            return Ok(HlpFlashQuote {
                target_asset: target.code(),
                collateral_debit: target_claim,
                collateral_credit: received,
                borrowed_claim: opposite,
                payment: payment_fee.effective_gross_for_credit(credit)?,
                reserve_credit: credit,
                discount_bps: discount,
                full: true,
            });
        }
        // Nemesis N120R3-HLP-01: see `require_frozen_hlp_rescue_price`.
        if self.hlp_frozen(target) {
            self.require_frozen_hlp_rescue_price(&risk, &[MarketAsset::Base, MarketAsset::Quote])?;
        }
        let prices = current_hlp_curve_prices(self)?;
        let nav = engine::hlp_share_nav_nad_with_prices(self, target, prices)?;
        let interest = debt.saturating_sub(vault.debt_principal);
        // Paying the funding takes only its protocol share from cash. A
        // previously frozen vault can regain full backing as its opposite
        // srLP claim grows. It still needs a positive atomic payment to resume
        // its hedge; otherwise its receipts would remain frozen forever.
        let credit = gap
            .max(
                self.side(borrowed)
                    .fees
                    .ledger
                    .protocol_share(interest)?
                    .saturating_sub(self.side(borrowed).reserves.cash_reserve),
            )
            .max(u64::from(self.hlp_frozen(target)));
        let payment_value = engine::asset_value_in_target_nad_with_prices(self, prices, borrowed, credit, target)?;
        let normalized_credit = self.normalize_amount(u128::from(credit), self.side(borrowed).asset_decimals)?;
        // The collateral worth the credit at the reference does not depend on
        // the discount: the search below converts it once (Nemesis P154-HLP-01).
        let fair = Price::amount_for(normalized_credit, reference, Rounding::Up)?;
        let collateral_at = |discount_bps: u16| -> Result<(u64, u64)> {
            let received = mul_div_ceil_u128(
                fair,
                u128::from(BPS_DENOMINATOR),
                u128::from(BPS_DENOMINATOR - discount_bps),
            )?;
            let net = self.denormalize_amount_ceil(received, self.side(target).asset_decimals)?;
            let gross = collateral_fee.effective_gross_for_credit(net)?;
            Ok((gross, collateral_fee.unwind_credit(gross)?))
        };
        // The ramp is a ceiling. Reduce it where necessary to retain positive
        // full-value NAV after both collateral transfer fees and the discount.
        let affordable = |bps| -> Result<bool> {
            let (gross, _) = collateral_at(bps)?;
            let removed = self.normalize_amount(u128::from(gross), self.side(target).asset_decimals)?;
            Ok(gross <= target_claim
                && removed < nav.checked_add(payment_value).ok_or(ErrorCode::MarketMathOverflow)?)
        };
        require!(affordable(0)?, ErrorCode::HlpSettlementUnavailable);
        let mut low = 0_u16;
        let mut high = discount;
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            if affordable(mid)? {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        let (collateral_debit, collateral_credit) = collateral_at(low)?;
        // Released collateral rounds up so even a one-atom payment can unfreeze
        // a vault. The payer covers that rounding: the credit rises to the
        // discounted value of the collateral actually released. A larger
        // payment only improves the affordability the discount search proved.
        let released_nad = self.normalize_amount(u128::from(collateral_credit), self.side(target).asset_decimals)?;
        let owed_nad = mul_div_ceil_u128(
            Price::value_at(released_nad, reference, Rounding::Up)?,
            u128::from(BPS_DENOMINATOR - low),
            u128::from(BPS_DENOMINATOR),
        )?;
        let credit = credit.max(self.denormalize_amount_ceil(owed_nad, self.side(borrowed).asset_decimals)?);
        require_gte!(
            self.side(target).reserves.cash_reserve,
            collateral_debit,
            ErrorCode::InsufficientLiquidity
        );
        Ok(HlpFlashQuote {
            target_asset: target.code(),
            collateral_debit,
            collateral_credit,
            borrowed_claim: opposite,
            payment: payment_fee.effective_gross_for_credit(credit)?,
            reserve_credit: credit,
            discount_bps: low,
            full: false,
        })
    }

    /// Nemesis N120R3-HLP-01. Settling a frozen vault's partial rescue resumes
    /// its hedge at the live spot, while the rescue is judged and its collateral
    /// priced at the symmetric risk EMA. It runs only while each listed asset's
    /// spot sits at most `HLP_FROZEN_RESCUE_MAX_DIVERGENCE_BPS`, divided by the
    /// curve's peak amplification, above the lower of its symmetric and
    /// directional risk EMAs. A push within the transaction raises one spot
    /// price and neither reference; after a genuine move the directional EMA
    /// has already followed it, so a push back toward a lagging symmetric EMA
    /// fails too. A concentrated curve moves that many times more reserves per
    /// price move, which a flat band did not bound (P160-01). The quote checks
    /// both assets; settle checks the target only, since a fall in its price,
    /// which an honest keeper's sale of the collateral through Dusk causes,
    /// pays ordinary LPs rather than the caller (P160-02).
    #[inline(never)]
    fn require_frozen_hlp_rescue_price(&self, risk: &Risk, assets: &[MarketAsset]) -> Result<()> {
        let spot = self
            .current_concentrated_spot_prices_e18()?
            .ok_or(ErrorCode::InvalidSettlementPrice)?;
        let amplification = u128::from(self.config.amm.peak_amplification_nad).max(u128::from(NAD));
        for &asset in assets {
            let price = match asset {
                MarketAsset::Base => spot.base_e18,
                MarketAsset::Quote => spot.quote_e18,
            };
            let reference = self.pessimistic_collateral_price_e18(asset, risk, true);
            require!(reference > 0, ErrorCode::InvalidSettlementPrice);
            let ceiling = reference
                .checked_add(mul_div_u128(
                    reference,
                    u128::from(recovery::HLP_FROZEN_RESCUE_MAX_DIVERGENCE_BPS) * u128::from(NAD),
                    u128::from(BPS_DENOMINATOR) * amplification,
                )?)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            require!(price <= ceiling, ErrorCode::InvalidSettlementPrice);
        }
        Ok(())
    }

    pub(crate) fn begin_hlp_flash_recovery(&mut self, quote: HlpFlashQuote) -> Result<()> {
        let target = MarketAsset::try_from_code(quote.target_asset)?;
        self.require_hlp_flash_idle(target)?;
        require!(
            quote.collateral_debit > 0 && quote.reserve_credit > 0,
            ErrorCode::AmountZero
        );
        if quote.full && !self.hlp_frozen(target) && !self.curve_wiped() {
            let vault = match target {
                MarketAsset::Base => self.base_hlp_vault,
                MarketAsset::Quote => self.quote_hlp_vault,
            };
            require!(
                vault.srlp_shares > 0 && vault.debt_shares > 0,
                ErrorCode::HlpNotLiquidatable
            );
            let basis = self.hlp_curve_basis_from_reserves_nad(self.curve_reserves_nad()?)?;
            self.freeze_hlp_vault_from_basis(target, &basis)?;
        }
        let reserve = &mut self.side_mut(target).reserves;
        reserve.cash_reserve = reserve
            .cash_reserve
            .checked_sub(quote.collateral_debit)
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        reserve.flash_receivable = reserve
            .flash_receivable
            .checked_add(quote.collateral_debit)
            .ok_or(ErrorCode::ReserveOverflow)?;
        let vault = match target {
            MarketAsset::Base => &mut self.base_hlp_vault,
            MarketAsset::Quote => &mut self.quote_hlp_vault,
        };
        vault.flash_collateral_debit = quote.collateral_debit;
        self.assert_virtual_reserve_invariant(target)
    }

    pub(crate) fn settle_hlp_flash_recovery(
        &mut self,
        quote: HlpFlashQuote,
        slot: u64,
    ) -> Result<(HlpRebalanceReceipt, HlpRebalanceReceipt)> {
        require!(!quote.full, ErrorCode::InvalidLiquidationSession);
        let target = MarketAsset::try_from_code(quote.target_asset)?;
        let borrowed = target.opposite();
        let vault = match target {
            MarketAsset::Base => self.base_hlp_vault,
            MarketAsset::Quote => self.quote_hlp_vault,
        };
        require_eq!(
            vault.flash_collateral_debit,
            quote.collateral_debit,
            ErrorCode::InvalidLiquidationSession
        );
        self.checkpoint_hlp_yield_from_srlp(MarketAsset::Base)?;
        self.checkpoint_hlp_yield_from_srlp(MarketAsset::Quote)?;
        // A frozen vault may have recovered positive full value while its
        // hedge was paused. This funded settlement is the point where it
        // resumes: reconstruct its indexed debt and equity before applying
        // the payment, so the payment cannot disappear into the static tranche.
        if self.hlp_frozen(target) {
            // Nemesis N120R3-HLP-01: the hedge resumes at this spot.
            self.require_frozen_hlp_rescue_price(&self.current_risk_at_slot(slot)?, &[target])?;
            self.clear_frozen_hlp(target)?;
        }
        // Compose with the actual current state. Swaps, other loans, and srLP
        // operations in the middle are never overwritten with a begin snapshot.
        let mut end = self.integrated_curve_state_nad()?;
        let prices = current_hlp_curve_prices(self)?;
        let payment_value =
            engine::asset_value_in_target_nad_with_prices(self, prices, borrowed, quote.reserve_credit, target)?;
        let removed = self.normalize_amount(u128::from(quote.collateral_debit), self.side(target).asset_decimals)?;
        let payment = self.normalize_amount(u128::from(quote.reserve_credit), self.side(borrowed).asset_decimals)?;
        let signed_payment = i128::try_from(payment).map_err(|_| ErrorCode::MarketMathOverflow)?;
        let signed_value = i128::try_from(payment_value).map_err(|_| ErrorCode::MarketMathOverflow)?;
        if target == MarketAsset::Base {
            end.base_hlp_equity = end
                .base_hlp_equity
                .checked_add(payment_value)
                .and_then(|v| v.checked_sub(removed))
                .ok_or(ErrorCode::Undercollateralized)?;
            require!(end.base_hlp_equity > 0, ErrorCode::Undercollateralized);
            end.ordinary_base_book_offset = end
                .ordinary_base_book_offset
                .checked_sub(signed_value)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            end.ordinary_quote_book_offset = end
                .ordinary_quote_book_offset
                .checked_add(signed_payment)
                .ok_or(ErrorCode::MarketMathOverflow)?;
        } else {
            end.quote_hlp_equity = end
                .quote_hlp_equity
                .checked_add(payment_value)
                .and_then(|v| v.checked_sub(removed))
                .ok_or(ErrorCode::Undercollateralized)?;
            require!(end.quote_hlp_equity > 0, ErrorCode::Undercollateralized);
            end.ordinary_quote_book_offset = end
                .ordinary_quote_book_offset
                .checked_sub(signed_value)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            end.ordinary_base_book_offset = end
                .ordinary_base_book_offset
                .checked_add(signed_payment)
                .ok_or(ErrorCode::MarketMathOverflow)?;
        }
        let reserve = &mut self.side_mut(target).reserves;
        reserve.flash_receivable = reserve
            .flash_receivable
            .checked_sub(quote.collateral_debit)
            .ok_or(ErrorCode::BrokenInvariant)?;
        reserve.live_reserve = reserve
            .live_reserve
            .checked_sub(u128::from(quote.collateral_debit))
            .ok_or(ErrorCode::ReserveUnderflow)?;
        self.side_mut(borrowed).credit_reserve(quote.reserve_credit, true)?;
        let vault = match target {
            MarketAsset::Base => &mut self.base_hlp_vault,
            MarketAsset::Quote => &mut self.quote_hlp_vault,
        };
        vault.flash_collateral_debit = 0;
        let plan = engine::prepare_concentrated_hlp_transition_from_end(self, end, false, true, 0, 0)?;
        let receipts = plan.consume(self, crate::transitions::ProtocolCash::Required)?;
        self.finalize_amm_transition_and_observe_risk(slot)?;
        self.assert_market_invariants()?;
        Ok(receipts)
    }
}

#[cfg(test)]
mod tests {
    include!("../../../tests/transitions/liquidity_hlp_flash.rs");
}
