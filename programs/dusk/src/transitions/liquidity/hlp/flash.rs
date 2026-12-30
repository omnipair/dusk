//! Vault-wide external recovery. The temporary collateral receivable is backed
//! by the same-transaction settlement, never counted as spendable reserve cash.
use super::*;
use crate::transitions::LeverageCollateralFee;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, Debug, InitSpace)]
pub struct HlpFlashQuote {
    pub target_asset: u8,
    pub collateral_debit: u64,
    pub collateral_credit: u64,
    /// In an inventory purchase, payment assigned to the target vault.
    /// Otherwise the borrowed-token srLP claim frozen at begin. A full
    /// terminal session uses this value even if an interleaved Dusk swap moves
    /// the live pro-rata srLP reserve ratio before settlement.
    pub borrowed_claim: u64,
    /// Spendable atoms required in the session's payment vault; includes the
    /// transfer fee from that vault to the market reserve.
    pub payment: u64,
    pub reserve_credit: u64,
    pub discount_bps: u16,
    pub full: bool,
    /// A partial rescue's vault equity in target-token atoms, judged at the
    /// quote on the vault's EMA-point claims with its short at the symmetric
    /// EMA. Settle resumes the vault with it, less the released collateral and
    /// plus the repayment (`HlpFlashSession`), so nothing that runs between
    /// begin and settle changes what the vault keeps.
    /// Zero for a full terminal session. For an inventory purchase this
    /// field records how much collateral the peer vault releases.
    pub reference_equity: u64,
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

    /// Whether a flash rescue of either vault is open. It fixed that vault's
    /// equity at begin, so no principal may enter the pool until it settles.
    pub(crate) fn hlp_flash_open(&self) -> bool {
        self.base_hlp_vault.flash_collateral_debit > 0 || self.quote_hlp_vault.flash_collateral_debit > 0
    }

    /// The pool cannot absorb a loss while a flash session is open: settle
    /// resumes the vault with the equity judged at its quote, so the vault's
    /// part of the loss would fall on the other LPs. A session lives within one
    /// transaction, so this only ever refuses the caller who opened it.
    pub(crate) fn require_no_loss_in_hlp_flash(&self, loss: u64) -> Result<()> {
        if loss > 0 {
            self.require_hlp_flash_idle(MarketAsset::Base)?;
            self.require_hlp_flash_idle(MarketAsset::Quote)?;
        }
        Ok(())
    }

    /// The quote, and the equity a partial rescue's vault resumes with, in
    /// market units: its `reference_equity` before it is read in whole atoms,
    /// plus the repayment and less the released collateral. In whole atoms the
    /// rest would go to the srLP outside the vault, again with every rescue.
    pub(crate) fn price_hlp_flash_recovery(
        &self,
        target: MarketAsset,
        collateral_fee: LeverageCollateralFee,
        payment_fee: LeverageCollateralFee,
    ) -> Result<(HlpFlashQuote, u128)> {
        self.require_hlp_flash_idle(target)?;
        let other = target.opposite();
        if self.hlp_funding_limit.has_spot_ledger() {
            self.require_hlp_flash_idle(other)?;
            if !self.curve_wiped()
                && self.amm.frozen_hlp_mask == 0
                && (self.hlp_funding_limit.spot_position(target).amount(other) < 0
                    || self.hlp_funding_limit.spot_position(other).amount(target) > 0)
            {
                return self.price_spot_flash(target, collateral_fee, payment_fee);
            }
        }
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
        let current_slot = self.amm.last_observation_slot;
        let risk = self.current_risk_at_slot(current_slot)?;
        let reference = match target {
            MarketAsset::Base => risk.base_price_ema_e18,
            MarketAsset::Quote => risk.quote_price_ema_e18,
        };
        require!(reference > 0, ErrorCode::InvalidSettlementPrice);
        // A terminal close burns the vault's live srLP shares, so it is judged
        // and priced on the live claims, as the native close is. A push cannot
        // force it on a vault solvent at the EMA point: at one price a curve
        // position is worth least at that price's point, so moving the live
        // point only raises its value there.
        let opposite = engine::hlp_full_underlying_amount(self, target, borrowed)?;
        let target_claim = engine::hlp_full_underlying_amount(self, target, target)?;
        let gap = debt.saturating_sub(opposite);
        // Rounding alone opens no rescue.
        let rounding_gap = engine::hlp_rounding_atoms(self, borrowed)?;
        // With an interest deficit any vault may be wound down by a full
        // terminal settlement, solvent or not (product decision 2026-11-17).
        let wind_down = self.curve_wiped();
        // A solvent vault need not wait for the native recovery swap's
        // critical-stress boundary. The fixed payment repairs the funding gap
        // while the affordable-discount check below preserves positive NAV.
        let combined_target = self.spot_claim(target, target, target_claim)?;
        let combined_other = self.spot_claim(target, borrowed, opposite)?;
        let ema_collateral =
            self.hlp_ema_collateral_value_in_borrowed(target, combined_target, combined_other, Some(current_slot))?;
        let full = wind_down || ema_collateral <= debt;
        require!(
            wind_down
                || self.hlp_frozen(target)
                || gap > rounding_gap
                || (full && self.hlp_funding_limit.spot_position(target) != Default::default()),
            ErrorCode::HlpNotLiquidatable
        );
        // Reuse the native recovery incentive's health bands. Payment is frozen
        // against the symmetric EMA, independently of the route's execution.
        // A gap an external write-off or rounding opened earns no discount, as it
        // earns no swap recovery bonus.
        let discount_for = |gap: u64, opposite: u64| -> u16 {
            if opposite == 0 {
                recovery::HLP_RECOVERY_MAX_DISCOUNT_BPS
            } else {
                (u128::from(gap.saturating_sub(vault.write_off_recovery_exempt.saturating_add(rounding_gap)))
                    * recovery::HLP_RECOVERY_SAFE_DENOMINATOR
                    * u128::from(recovery::HLP_RECOVERY_MAX_DISCOUNT_BPS)
                    / u128::from(opposite))
                .min(u128::from(recovery::HLP_RECOVERY_MAX_DISCOUNT_BPS)) as u16
            }
        };
        if full {
            // A terminal close consumes the entire position, including fills.
            let target_claim = combined_target;
            let opposite = combined_other;
            require_gte!(
                self.side(target).reserves.cash_reserve,
                target_claim,
                ErrorCode::InsufficientLiquidity
            );
            let received = collateral_fee.unwind_credit(target_claim)?;
            let normalized = self.normalize_amount(u128::from(received), self.side(target).asset_decimals)?;
            let fair = Price::value_at(normalized, reference, Rounding::Down)?;
            // The discount is judged on the EMA-point claims, as the partial
            // rescue is, and applies to no more collateral than the vault
            // holds there, so a push before the quote cannot enlarge it.
            // Release and payment stay on the live claims. Whether the point
            // exists does not depend on a push; where it does not, the live
            // claims keep the close open.
            let (point_target, point_opposite) = match self.hlp_flash_claims_nad(target, &risk) {
                Ok((point_target, point_borrowed)) => (
                    point_target,
                    self.denormalize_amount_floor(point_borrowed, self.side(borrowed).asset_decimals)?,
                ),
                Err(_) => (normalized, opposite),
            };
            let discount = discount_for(debt.saturating_sub(point_opposite), point_opposite);
            let discounted = fair
                .checked_sub(mul_div_ceil_u128(
                    Price::value_at(point_target.min(normalized), reference, Rounding::Down)?,
                    u128::from(discount),
                    u128::from(BPS_DENOMINATOR),
                )?)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            let credit = self.denormalize_amount_ceil(discounted, self.side(borrowed).asset_decimals)?;
            require!(credit > 0, ErrorCode::AmountZero);
            let quote = HlpFlashQuote {
                target_asset: target.code(),
                collateral_debit: target_claim,
                collateral_credit: received,
                borrowed_claim: opposite,
                payment: payment_fee.effective_gross_for_credit(credit)?,
                reserve_credit: credit,
                discount_bps: discount,
                full: true,
                reference_equity: 0,
            };
            return Ok((quote, 0));
        }
        // A partial rescue resumes the hedge, so it is judged on claims no
        // push moves: a frozen vault's EMA-point claims, an unfrozen vault's
        // own. A push that lifts a terminal vault's live value out of the
        // close lands here and fails the equity check.
        let (target_nad, borrowed_nad) = self.hlp_flash_claims_nad(target, &risk)?;
        let opposite = self.denormalize_amount_floor(borrowed_nad, self.side(borrowed).asset_decimals)?;
        let target_claim = self.denormalize_amount_floor(target_nad, self.side(target).asset_decimals)?;
        let gap = debt.saturating_sub(opposite);
        let discount = discount_for(gap, opposite);
        // Bound the EMA lag: see `require_frozen_hlp_rescue_price`.
        if self.hlp_frozen(target) {
            self.require_frozen_hlp_rescue_price(&risk, target)?;
        }
        // A gate only: settle rebuilds the vault at the live mark and refuses
        // negative equity there. No amount below depends on spot.
        engine::hlp_share_nav_nad_with_prices(self, target, current_hlp_curve_prices(self)?)?;
        let debt_nad = self.normalize_amount(u128::from(debt), self.side(borrowed).asset_decimals)?;
        // The vault's equity at the reference: its claims less the debt, the
        // short valued at the symmetric EMA. A shortfall rounds up and a
        // surplus down, against the vault.
        let short = signed(borrowed_nad)?
            .checked_sub(signed(debt_nad)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let short_value = signed(Price::amount_for(
            short.unsigned_abs(),
            reference,
            if short < 0 { Rounding::Up } else { Rounding::Down },
        )?)?;
        let nav = signed(target_nad)?
            .checked_add(if short < 0 { -short_value } else { short_value })
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let reference_equity_nad = u128::try_from(nav).map_err(|_| ErrorCode::Undercollateralized)?;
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
        let normalized_credit = self.normalize_amount(u128::from(credit), self.side(borrowed).asset_decimals)?;
        // Released collateral is priced at the higher of the reference and the
        // target's live spot: a push up only raises the caller's price.
        let spot = self
            .current_concentrated_spot_prices_e18()?
            .ok_or(ErrorCode::InvalidSettlementPrice)?;
        let collateral_price = reference.max(match target {
            MarketAsset::Base => spot.base_e18,
            MarketAsset::Quote => spot.quote_e18,
        });
        // What a repayment adds to the equity. It clears the shortfall at the
        // price the shortfall was counted at. Anything beyond it buys back
        // collateral at the price collateral is released at: at a lagging
        // reference it would be worth more than it paid, out of the srLP
        // outside the vault.
        let shortfall = if short < 0 { short.unsigned_abs() } else { 0 };
        let payment_value = |credit_nad: u128| -> Result<i128> {
            let covered = credit_nad.min(shortfall);
            signed(Price::amount_for(covered, reference, Rounding::Down)?)?
                .checked_add(signed(Price::amount_for(
                    credit_nad - covered,
                    collateral_price,
                    Rounding::Down,
                )?)?)
                .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
        };
        let resumed_equity = |credit_nad: u128, gross: u64| -> Result<i128> {
            let removed = self.normalize_amount(u128::from(gross), self.side(target).asset_decimals)?;
            nav.checked_add(payment_value(credit_nad)?)
                .and_then(|equity| equity.checked_sub(signed(removed).ok()?))
                .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
        };
        // The collateral worth the credit at that price does not depend on
        // the discount: the search below converts it once.
        let fair = Price::amount_for(normalized_credit, collateral_price, Rounding::Up)?;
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
            Ok(gross <= target_claim && resumed_equity(normalized_credit, gross)? > 0)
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
            Price::value_at(released_nad, collateral_price, Rounding::Up)?,
            u128::from(BPS_DENOMINATOR - low),
            u128::from(BPS_DENOMINATOR),
        )?;
        let credit = credit.max(self.denormalize_amount_ceil(owed_nad, self.side(borrowed).asset_decimals)?);
        require_gte!(
            self.side(target).reserves.cash_reserve,
            collateral_debit,
            ErrorCode::InsufficientLiquidity
        );
        let equity_nad = u128::try_from(resumed_equity(
            self.normalize_amount(u128::from(credit), self.side(borrowed).asset_decimals)?,
            collateral_debit,
        )?)
        .map_err(|_| ErrorCode::Undercollateralized)?;
        require!(equity_nad > 0, ErrorCode::Undercollateralized);
        let quote = HlpFlashQuote {
            target_asset: target.code(),
            collateral_debit,
            collateral_credit,
            borrowed_claim: opposite,
            payment: payment_fee.effective_gross_for_credit(credit)?,
            reserve_credit: credit,
            discount_bps: low,
            full: false,
            reference_equity: self.denormalize_amount_floor(reference_equity_nad, self.side(target).asset_decimals)?,
        };
        Ok((quote, equity_nad))
    }

    /// The (target, borrowed) claims, in nad, a flash rescue judges and
    /// settles a vault on. A frozen vault's pro-rata srLP claims are read
    /// where a fee-free swap from the priced point P would bring the mark to
    /// the symmetric base risk EMA: R* = R + P* - P. A swap in the same
    /// transaction does not move P*: on a native curve it moves P along the
    /// curve, and on an oracle-guided one along the invariant P* shares. An
    /// unfrozen vault is re-hedged by every swap and keeps its current claims.
    #[inline(never)]
    fn hlp_flash_claims_nad(&self, target: MarketAsset, risk: &Risk) -> Result<(u128, u128)> {
        let borrowed = target.opposite();
        let shares = u128::from(match target {
            MarketAsset::Base => self.base_hlp_vault.srlp_shares,
            MarketAsset::Quote => self.quote_hlp_vault.srlp_shares,
        });
        let pro_rata = |asset: MarketAsset, reserve: u128| {
            mul_div_u128(reserve, shares, u128::from(self.side(asset).shares.srlp_supply))
        };
        if !self.hlp_frozen(target) || self.curve_wiped() || !self.amm.initialized {
            // In market units, not whole atoms: the vault resumes with these.
            let claim = |asset: MarketAsset| -> Result<u128> {
                pro_rata(
                    asset,
                    self.normalize_amount(u128::from(self.curve_reserve(asset)?), self.side(asset).asset_decimals)?,
                )
            };
            return Ok((claim(target)?, claim(borrowed)?));
        }
        let point = self.ordinary_curve_point_nad()?;
        let at_reference = match self.bounded_curve()? {
            Some(curve) => curve.invariant_point_at_price_e18(point, risk.base_price_ema_e18)?,
            None => self
                .current_concentrated_curve_geometry()?
                .ok_or(ErrorCode::BrokenInvariant)?
                .point_at_price_e18_prevalidated(
                    risk.base_price_ema_e18,
                    self.amm.concentrated_curve_cache.tail_liquidity,
                )?,
        };
        let reserves = self.curve_reserves_nad()?;
        let claim = |asset: MarketAsset, reserve: u128, star: u128, priced: u128| -> Result<u128> {
            let shifted = reserve
                .checked_add(star)
                .and_then(|v| v.checked_sub(priced))
                .filter(|v| *v > 0)
                .ok_or(ErrorCode::InsufficientLiquidity)?;
            pro_rata(asset, shifted)
        };
        let base = claim(
            MarketAsset::Base,
            reserves.base,
            at_reference.base_reserve,
            point.base_reserve,
        )?;
        let quote = claim(
            MarketAsset::Quote,
            reserves.quote,
            at_reference.quote_reserve,
            point.quote_reserve,
        )?;
        Ok(match target {
            MarketAsset::Base => (base, quote),
            MarketAsset::Quote => (quote, base),
        })
    }

    /// A frozen vault's partial rescue reads its claims at the EMA point and
    /// prices its payment at the symmetric EMA, so a push in the transaction
    /// moves neither. EMA lag remains: after a genuine move the EMA point
    /// trails spot, and a rescue would transfer the lag's value between the
    /// vault and ordinary LPs, more on a concentrated curve. The quote
    /// therefore runs only while each symmetric EMA is within
    /// `HLP_FROZEN_RESCUE_MAX_DIVERGENCE_BPS` of the directional EMAs: at most
    /// that above its own asset's, and at most that below the price the other
    /// asset's implies. A directional EMA follows a fall at once, so this
    /// bounds the lag after a genuine move in either direction. It reads no
    /// spot price: a swap can only lower a directional EMA, so a push in the
    /// transaction can only close the band. On a guided curve a genuine move
    /// arrives with a report: every trade caps the directional EMAs at its
    /// start mark too, so a push that undoes the report's move still records
    /// it.
    /// Settle has no band: no amount it applies depends on spot, and a keeper
    /// may sell the released collateral through Dusk inside the session.
    #[inline(never)]
    fn require_frozen_hlp_rescue_price(&self, risk: &Risk, target: MarketAsset) -> Result<()> {
        let band = u128::from(BPS_DENOMINATOR + recovery::HLP_FROZEN_RESCUE_MAX_DIVERGENCE_BPS);
        let bps = u128::from(BPS_DENOMINATOR);
        // A base vault reads only the symmetric base EMA (its reference, its
        // EMA point and its collateral value), so only the base pair binds it.
        // A quote vault reads both: its point at the base EMA, its reference
        // at the quote EMA.
        let pairs = match target {
            MarketAsset::Base => 1,
            MarketAsset::Quote => 2,
        };
        for (symmetric, own, other) in [
            (
                risk.base_price_ema_e18,
                risk.directional_base_price_ema_e18,
                risk.directional_quote_price_ema_e18,
            ),
            (
                risk.quote_price_ema_e18,
                risk.directional_quote_price_ema_e18,
                risk.directional_base_price_ema_e18,
            ),
        ]
        .into_iter()
        .take(pairs)
        {
            require!(symmetric > 0 && own > 0 && other > 0, ErrorCode::InvalidSettlementPrice);
            // Lag after a fall in this asset: its directional EMA followed.
            require!(
                symmetric <= mul_div_u128(own, band, bps)?,
                ErrorCode::InvalidSettlementPrice
            );
            // Lag after a rise in this asset: the other asset's directional EMA
            // followed its fall, so symmetric * other must stay near one.
            let product = mul_div_u128(symmetric, other, PRICE_SCALE)?;
            require!(
                product.checked_mul(band).is_none_or(|v| v >= PRICE_SCALE * bps),
                ErrorCode::InvalidSettlementPrice
            );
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
        resumed_equity_nad: u128,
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
        // Zero resumed equity marks an inventory purchase. Funding rescues
        // always resume with strictly positive equity.
        if resumed_equity_nad == 0 {
            return self.settle_spot_flash(target, quote);
        }
        // Keep the priced point the unfreeze would move.
        let pre = self.ordinary_curve_point_nad()?;
        // A frozen vault may have recovered positive full value while its
        // hedge was paused. This funded settlement is the point where it
        // resumes: reconstruct its indexed debt and equity before applying
        // the payment, so the payment cannot disappear into the static tranche.
        // Clearing the freeze drops its offsets and with them the priced point,
        // which would value both vaults at the price the vault froze at.
        if self.hlp_frozen(target) {
            self.clear_frozen_hlp(target)?;
            self.preserve_hlp_pricing_point(pre)?;
        }
        // Compose with the actual current state. Swaps, other loans, and srLP
        // operations in the middle are never overwritten with a begin snapshot.
        let end_price_e18 = current_hlp_curve_prices(self)?.base_in_quote_e18();
        let mut end = self.integrated_curve_state_nad()?;
        // The vault resumes with the equity the quote judged, not its equity
        // at the live mark: a swap between begin and settle, which may also
        // re-hedge the other vault at a pushed price, moves nothing it keeps.
        // The ordinary book takes the difference and the repayment, so book
        // plus equity plus the released collateral is conserved exactly.
        require!(resumed_equity_nad > 0, ErrorCode::Undercollateralized);
        let removed = self.normalize_amount(u128::from(quote.collateral_debit), self.side(target).asset_decimals)?;
        let payment = self.normalize_amount(u128::from(quote.reserve_credit), self.side(borrowed).asset_decimals)?;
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
        let kept = signed(*vault_equity)?
            .checked_sub(signed(resumed_equity_nad)?)
            .and_then(|kept| kept.checked_sub(signed(removed).ok()?))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        *vault_equity = resumed_equity_nad;
        *target_book = target_book.checked_add(kept).ok_or(ErrorCode::MarketMathOverflow)?;
        *borrowed_book = borrowed_book
            .checked_add(signed(payment)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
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
        let plan = engine::prepare_concentrated_hlp_transition_from_end(self, end, false, end_price_e18, 0, 0)?;
        let receipts = plan.consume(self, crate::transitions::ProtocolCash::Required)?;
        // The rescue moves no executable price. The finalize below still
        // refreshes the cache and observes risk.
        self.preserve_hlp_pricing_point(pre)?;
        self.hlp_funding_limit.record_funding_rescue(slot)?;
        self.finalize_amm_transition_and_observe_risk(slot)?;
        self.assert_market_invariants()?;
        Ok(receipts)
    }
}

fn signed(value: u128) -> Result<i128> {
    i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow.into())
}

#[cfg(test)]
mod tests {
    include!("../../../tests/transitions/liquidity_hlp_flash.rs");
}
