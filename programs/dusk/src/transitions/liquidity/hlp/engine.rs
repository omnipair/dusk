use super::*;

#[cfg(test)]
mod tests {
    include!("../../../tests/transitions/liquidity_hlp_engine.rs");
}

#[cfg(test)]
mod exit_tests {
    include!("../../../tests/transitions/liquidity_hlp_exit.rs");
}

#[cfg(test)]
mod deposit_limit_tests {
    include!("../../../tests/transitions/hlp_deposit_limit.rs");
}

/// A deposit restarts a vault that holds nothing only when it is at least
/// this many times the dust receipts left in it, so those receipts can take
/// at most about one basis point of the new cohort.
const HLP_DUST_RESTART_DEPOSIT_MULTIPLE: u128 = 10_000;

impl HlpVault {
    // The last live receipt closes the entire hedge, including backing that
    // must be settled to the protocol. Earlier exits settle only their units.
    fn exit_principal_shares(&self, amount: u64) -> Result<(u64, u64)> {
        require_gte!(self.hlp_supply, amount, ErrorCode::InsufficientBalance);
        let supply = self.principal_supply()?;
        Ok((if amount == self.hlp_supply { supply } else { amount }, supply))
    }
}

/// The borrowed atoms by which a rebuild can leave a vault's debt off its claim
/// with no funding owed: one debt share at the borrow index, and what one srLP
/// share claims (`Market::settle_hlp_equity`).
pub(super) fn hlp_rounding_atoms(market: &Market, borrowed: MarketAsset) -> Result<u64> {
    let side = market.side(borrowed);
    let share = market.curve_reserve(borrowed)?.div_ceil(side.shares.srlp_supply.max(1));
    let step = market.debt.borrow_index(borrowed).div_ceil(NAD as u128);
    Ok(u64::try_from(step).unwrap_or(u64::MAX).saturating_add(share))
}

/// The exposure a settlement in whole atoms can leave, in target NAD: what
/// `hlp_rounding_atoms` allows, plus one atom of the coarser mint, by which the
/// vault's floored srLP claim and its target equity round.
fn hlp_settlement_rounding_nad(market: &Market, target_asset: MarketAsset, prices: HlpCurvePrices) -> Result<u128> {
    let borrowed = target_asset.opposite();
    let step = hlp_rounding_atoms(market, borrowed)?;
    let value = |asset, atoms| asset_value_in_target_nad_with_prices(market, prices, asset, atoms, target_asset);
    // Inventory and debt are floored separately, so their difference can read
    // one unit above the atoms between them.
    value(borrowed, step)?
        .checked_add(value(borrowed, 1)?.max(value(target_asset, 1)?))
        .and_then(|rounding| rounding.checked_add(1))
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

/// The vault's hedge residual, or zero when it is dust or no more than
/// settlement rounding. Rounding is compared with the exposure itself:
/// `ideal_delta` is the trade that would close it, about twice as large in a
/// 2x vault.
fn recognized_hlp_residual_exposure(
    market: &Market,
    target_asset: MarketAsset,
    valuation: HlpValuation,
) -> Result<i128> {
    // Keep the absolute dust allowance at 0.00001 tokens at every market scale.
    // Saturation is exact for this min: an unrepresentable absolute cap can
    // never be tighter than the representable relative NAV cap.
    let absolute_cap = HLP_REBALANCE_DUST_MAX_NAD
        .saturating_mul(10_u128.saturating_pow(u32::from(market.amount_decimals()? - NAD_DECIMALS)));
    let dust = absolute_cap.min(valuation.nav_nad / HLP_REBALANCE_DUST_NAV_DENOMINATOR);
    if valuation.ideal_delta.unsigned_abs() <= dust
        || hlp_opposite_exposure_nad(valuation.values)?.unsigned_abs()
            <= hlp_settlement_rounding_nad(market, target_asset, valuation.prices)?
    {
        Ok(0)
    } else {
        Ok(valuation.ideal_delta)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SingleSidedLiquidityReceipt {
    pub deposit_amount: u64,
    pub borrowed_amount: u64,
    pub srlp_amount: u64,
    pub hlp_amount: u64,
    pub hlp_supply: u64,
    pub target_amount_out: u64,
    // Released principal retained in custody for protocol revenue.
    pub forfeited_principal: u64,
    pub debt_repaid: u64,
    pub interest_paid: u64,
    /// Protocol share of `interest_paid`, awaiting booking.
    pub protocol_paid: u64,
    pub rebalances: [HlpRebalanceReceipt; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HlpRebalanceReceipt {
    pub target_asset: MarketAsset,
    pub ideal_delta: i128,
    pub executed_delta: i128,
    pub residual_exposure: i128,
    pub current_swap_fee_eligible_srlp_shares: u64,
    pub srlp_mint_amount: u64,
    pub srlp_burn_amount: u64,
    pub debt_delta: i128,
    pub interest_paid: u64,
    /// Protocol share of `interest_paid`, moved from cash to
    /// `protocol_pending` by the funding settlement.
    pub protocol_paid: u64,
    pub nav_nad: u128,
    pub(crate) tracking_start_nav_nad: i128,
    /// Always zero: no tracking-loss budget is enforced, and the helpers that
    /// adjust tracking state return early on a zero budget.
    pub(crate) tracking_loss_budget_nad: u128,
    /// Frozen public-borrow interest only; hLP funding interest is ineligible.
    pub(crate) tracking_base_unrealized_interest: u64,
    /// Frozen public-borrow interest only; hLP funding interest is ineligible.
    pub(crate) tracking_quote_unrealized_interest: u64,
    pub(crate) tracking_start_srlp_shares: u64,
    pub(crate) tracking_start_srlp_supply: u64,
    pub(crate) tracking_retained_contribution_nad: i128,
    /// Internal controller signal: an explicit cash/collateral/debt/share cap
    /// clipped the requested preposition. Such a point is authoritative when
    /// all lifecycle guards pass, but cannot define a predictive derivative.
    pub(crate) preposition_capacity_bound: bool,
}

impl HlpRebalanceReceipt {
    /// Folds a receipt settled earlier in the same operation into this one:
    /// flows add up, srLP mints and burns net, the end state is this
    /// receipt's and the start state the earlier one's. In place, so a swap
    /// carries no second pair of receipts on its stack.
    pub(crate) fn absorb_earlier(&mut self, earlier: &Self) -> Result<()> {
        require!(self.target_asset == earlier.target_asset, ErrorCode::BrokenInvariant);
        let add = |a: i128, b: i128| a.checked_add(b).ok_or(ErrorCode::MarketMathOverflow);
        let add_atoms = |a: u64, b: u64| a.checked_add(b).ok_or(ErrorCode::MarketMathOverflow);
        let minted = add_atoms(earlier.srlp_mint_amount, self.srlp_mint_amount)?;
        let burned = add_atoms(earlier.srlp_burn_amount, self.srlp_burn_amount)?;
        self.ideal_delta = add(earlier.ideal_delta, self.ideal_delta)?;
        self.executed_delta = add(earlier.executed_delta, self.executed_delta)?;
        self.srlp_mint_amount = minted.saturating_sub(burned);
        self.srlp_burn_amount = burned.saturating_sub(minted);
        self.debt_delta = add(earlier.debt_delta, self.debt_delta)?;
        self.interest_paid = add_atoms(earlier.interest_paid, self.interest_paid)?;
        self.protocol_paid = add_atoms(earlier.protocol_paid, self.protocol_paid)?;
        self.current_swap_fee_eligible_srlp_shares = earlier.current_swap_fee_eligible_srlp_shares;
        self.tracking_start_nav_nad = earlier.tracking_start_nav_nad;
        self.tracking_loss_budget_nad = earlier.tracking_loss_budget_nad;
        self.tracking_base_unrealized_interest = earlier.tracking_base_unrealized_interest;
        self.tracking_quote_unrealized_interest = earlier.tracking_quote_unrealized_interest;
        self.tracking_start_srlp_shares = earlier.tracking_start_srlp_shares;
        self.tracking_start_srlp_supply = earlier.tracking_start_srlp_supply;
        self.tracking_retained_contribution_nad = earlier.tracking_retained_contribution_nad;
        self.preposition_capacity_bound = earlier.preposition_capacity_bound;
        Ok(())
    }
}

impl Default for HlpRebalanceReceipt {
    fn default() -> Self {
        Self {
            target_asset: MarketAsset::Base,
            ideal_delta: 0,
            executed_delta: 0,
            residual_exposure: 0,
            current_swap_fee_eligible_srlp_shares: 0,
            srlp_mint_amount: 0,
            srlp_burn_amount: 0,
            debt_delta: 0,
            interest_paid: 0,
            protocol_paid: 0,
            nav_nad: 0,
            tracking_start_nav_nad: 0,
            tracking_loss_budget_nad: 0,
            tracking_base_unrealized_interest: 0,
            tracking_quote_unrealized_interest: 0,
            tracking_start_srlp_shares: 0,
            tracking_start_srlp_supply: 0,
            tracking_retained_contribution_nad: 0,
            preposition_capacity_bound: false,
        }
    }
}

/// Identity-bound O(1) hLP ownership/debt reconstruction for the concentrated
/// curve. The quote fixes the ordinary tranche; this plan only realizes
/// accrued hLP funding interest and refinances both vaults to the quoted
/// zero-opposite-exposure endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConcentratedHlpTransition {
    frozen_hlp_mask: u8,
    expected_curve_revision: u64,
    expected_srlp_supply: u64,
    expected_base_srlp_shares: u64,
    expected_quote_srlp_shares: u64,
    expected_base_debt_shares: u128,
    expected_quote_debt_shares: u128,
    expected_base_debt_principal: u64,
    expected_quote_debt_principal: u64,
    expected_base_pricing_offset_nad: i128,
    expected_quote_pricing_offset_nad: i128,
    final_base_pricing_offset_nad: i128,
    final_quote_pricing_offset_nad: i128,
    final_srlp_supply: u64,
    /// The final point was translated to the end state's spot-preserving
    /// point and then scaled into inventory. A trade is priced against the
    /// unscaled point, so the trader never pays for the depth a funding
    /// payment removes; consume persists the scaled point.
    pricing_translated: bool,
    final_base_srlp_shares: u64,
    final_quote_srlp_shares: u64,
    final_base_debt_shares: u128,
    final_quote_debt_shares: u128,
    final_base_debt: u64,
    final_quote_debt: u64,
    final_base_hlp_live: u64,
    final_quote_hlp_live: u64,
    final_base_curve_reserve: u64,
    final_quote_curve_reserve: u64,
    base_output_rounding_carry: u64,
    quote_output_rounding_carry: u64,
    base_interest_paid: u64,
    quote_interest_paid: u64,
    /// What each vault's equity leaves beyond whole srLP shares, in target
    /// atoms (`Market::hold_exact_hlp_equity`).
    base_leftover: u64,
    quote_leftover: u64,
    // Gross amounts due only after funding and live credits have settled.
    // Planned reserve identities are measured before this optional payment.
    base_forfeited: u64,
    quote_forfeited: u64,
    base_receipt: HlpRebalanceReceipt,
    quote_receipt: HlpRebalanceReceipt,
}

fn signed_u64_delta(end: u64, start: u64) -> Result<i128> {
    if end >= start {
        Ok(i128::from(end - start))
    } else {
        Ok(-i128::from(start - end))
    }
}

fn concentrated_hlp_receipt(
    target_asset: MarketAsset,
    start_srlp_shares: u64,
    end_srlp_shares: u64,
    start_debt: u64,
    end_debt: u64,
    interest_paid: u64,
    nav_nad: u128,
    start_supply: u64,
) -> Result<HlpRebalanceReceipt> {
    Ok(HlpRebalanceReceipt {
        target_asset,
        ideal_delta: signed_u64_delta(end_debt, start_debt)?,
        executed_delta: signed_u64_delta(end_debt, start_debt)?,
        residual_exposure: 0,
        current_swap_fee_eligible_srlp_shares: start_srlp_shares,
        srlp_mint_amount: end_srlp_shares.saturating_sub(start_srlp_shares),
        srlp_burn_amount: start_srlp_shares.saturating_sub(end_srlp_shares),
        debt_delta: signed_u64_delta(end_debt, start_debt)?,
        interest_paid,
        protocol_paid: 0,
        nav_nad,
        tracking_start_nav_nad: i128::try_from(nav_nad).map_err(|_| ErrorCode::MarketMathOverflow)?,
        tracking_loss_budget_nad: 0,
        tracking_base_unrealized_interest: 0,
        tracking_quote_unrealized_interest: 0,
        tracking_start_srlp_shares: start_srlp_shares,
        tracking_start_srlp_supply: start_supply,
        tracking_retained_contribution_nad: 0,
        preposition_capacity_bound: false,
    })
}

/// The largest indexed debt, in shares and in atoms of `borrowed`, that `claim`
/// units of it cover.
fn hlp_debt_within(market: &Market, borrowed: MarketAsset, claim: u128) -> Result<(u128, u64)> {
    let index = market.debt.borrow_index(borrowed);
    require!(index >= NAD as u128, ErrorCode::DebtShareDivisionOverflow);
    let atoms = u128::from(market.denormalize_amount_floor(claim, market.side(borrowed).asset_decimals)?);
    // Shares are worth the whole atoms below shares * index.
    let shares = div_rem_native((atoms + 1) * NAD as u128 - 1, index).0;
    let debt = u64::try_from(Debt::shares_to_debt(shares, index)?).map_err(|_| ErrorCode::DebtMathOverflow)?;
    Ok((shares, debt))
}

/// What a vault holds after a rebuild.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SettledHlp {
    srlp_shares: u64,
    debt_shares: u128,
    debt: u64,
    /// Target atoms its holders are owed outside the position.
    leftover: u64,
    forfeited: u64,
}

impl Market {
    /// The position that keeps an active vault's `equity` whole at `prices`, the
    /// endpoint's own, which the next trade marks it at.
    ///
    /// The vault hedges what its srLP claims of the other token with a debt in
    /// whole steps. Any debt misses the claim by a part of a step, and that part
    /// can be worth any number of target atoms: a trade many times the pool makes
    /// one atom of the other token worth as many. So the debt is fixed first,
    /// just below the claim, and the shares then follow from equity and debt
    /// together: nothing passes to or from the srLP outside the vault, and the
    /// vault never owes more than it holds.
    ///
    /// Shares are whole too. One is worth about an atom of each token at launch
    /// and can be worth more later. The part of a share left over
    /// is split into a live-holder credit and a protocol amount attributable
    /// to directly burned receipts. Sub-atom dust is outside both amounts.
    ///
    /// `outside` is what the `supply` shares outside active vaults claim of the
    /// base and the quote.
    fn settle_hlp_equity(
        &self,
        target: MarketAsset,
        prices: HlpCurvePrices,
        equity: u128,
        outside: (u128, u128),
        supply: u64,
    ) -> Result<SettledHlp> {
        if equity == 0 {
            return Ok(SettledHlp::default());
        }
        let borrowed = target.opposite();
        let (own, other) = match target {
            MarketAsset::Base => outside,
            MarketAsset::Quote => (outside.1, outside.0),
        };
        let supply = u128::from(supply);
        let in_target = |amount: u128| prices.convert(amount, borrowed, target, Rounding::Down);
        let outside_value = own
            .checked_add(prices.convert(other, borrowed, target, Rounding::Up)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let borrowed_atom = self.normalize_amount(1, self.side(borrowed).asset_decimals)?;
        let live = |debt: u64| {
            u128::from(debt)
                .checked_mul(borrowed_atom)
                .ok_or(ErrorCode::MarketMathOverflow)
        };
        // Equity and debt together, which the shares must be worth.
        let worth = |debt: u64| -> Result<u128> {
            in_target(live(debt)?)?
                .checked_add(equity)
                .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
        };
        let covered_by = |shares: u128| hlp_debt_within(self, borrowed, mul_div_u128(shares, other, supply)?);
        let (mut debt_shares, mut debt) = covered_by(mul_div_u128(supply, equity, own)?)?;
        let value = worth(debt)?;
        let (mut shares, rest) = mul_div_rem_u128(supply, value, outside_value)?;
        // The value beyond whole shares, or none where they are worth more.
        let mut rest = Some(div_rem_native(rest, supply).0);
        // Where one share claims more than a step of debt, a share fewer no
        // longer covers that debt. It takes the debt it does cover, unless that
        // would leave the vault more than its equity.
        let short = match (checked_product(shares, other), checked_product(live(debt)?, supply)) {
            (Some(claim), Some(debt)) => claim < debt,
            _ => true,
        };
        if short {
            let covered = covered_by(shares)?;
            if covered.1 < debt {
                let left = rest.and_then(|rest| rest.checked_sub(value - worth(covered.1).ok()?));
                if left.is_some() || rest > Some(equity / 2) {
                    (debt_shares, debt) = covered;
                    rest = left;
                }
            }
        }
        // Then what is left of a share would leave the position owing what it is
        // worth, or worth more than the vault. Only a vault of a few shares can
        // come to that. It holds none, and its holders are owed all of it.
        if rest.is_none_or(|rest| rest > equity / 2) {
            (shares, debt_shares, debt, rest) = (0, 0, 0, Some(equity));
        }
        let vault = match target {
            MarketAsset::Base => &self.base_hlp_vault,
            MarketAsset::Quote => &self.quote_hlp_vault,
        };
        let gross = self.denormalize_amount_floor(rest.unwrap_or(0).min(equity), self.side(target).asset_decimals)?;
        let (leftover, forfeited) = vault.split_hlp_leftover(gross)?;
        Ok(SettledHlp {
            srlp_shares: u64::try_from(shares).map_err(|_| ErrorCode::SupplyOverflow)?,
            debt_shares,
            debt,
            leftover,
            forfeited,
        })
    }
}

pub(crate) fn prepare_concentrated_hlp_transition(
    market: &Market,
    start: &IntegratedCurveState,
    quote: &ConcentratedIntegratedAmmQuote,
    asset_in: MarketAsset,
) -> Result<ConcentratedHlpTransition> {
    let asset_out = asset_in.opposite();
    let decimals = market.side(asset_out).asset_decimals;
    let atom_scale = 10_u128
        .checked_pow(u32::from(market.amount_decimals()? - decimals))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let (start_ordinary, end_ordinary) = match asset_out {
        MarketAsset::Base => (start.ordinary_base, quote.integrated.executable.curve.end.base_reserve),
        MarketAsset::Quote => (
            start.ordinary_quote,
            quote.integrated.executable.curve.end.quote_reserve,
        ),
    };
    // Cash debits the floor of the fractional curve output, while the quote
    // floors the remaining ordinary reserve. The two floors can leave one
    // extra raw atom in the live-reserve identity.
    require_eq!(
        start_ordinary
            .checked_sub(end_ordinary)
            .ok_or(ErrorCode::BrokenInvariant)?,
        quote.integrated.executable.curve.amount_out,
        ErrorCode::BrokenInvariant
    );
    let ordinary_gross_out = quote
        .gross_amount_out
        .checked_sub(quote.recovery.bonus_output)
        .ok_or(ErrorCode::BrokenInvariant)?;
    let raw_output_nad = u128::from(ordinary_gross_out)
        .checked_mul(atom_scale)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let fractional_output = quote
        .integrated
        .executable
        .curve
        .amount_out
        .checked_sub(raw_output_nad)
        .ok_or(ErrorCode::BrokenInvariant)?;
    require!(fractional_output < atom_scale, ErrorCode::BrokenInvariant);
    // With start - end = exact output, the only rounding term is the borrow
    // when the output's fractional atom exceeds the start's fractional atom.
    let rounding_carry = u64::from(start_ordinary % atom_scale < fractional_output);
    prepare_concentrated_hlp_transition_from_end(
        market,
        quote.integrated.executable.end,
        false,
        quote.end_price_e18,
        if asset_out == MarketAsset::Base {
            rounding_carry
        } else {
            0
        },
        if asset_out == MarketAsset::Quote {
            rounding_carry
        } else {
            0
        },
    )
}

/// Adds the hLP funding-recovery tranche to a Spot quote. The complete
/// input remains on the ordinary curve; only the incremental price improvement
/// is paid by the hLP whose borrowed asset matches `asset_in`.
/// `start_price_e18` is the current spot when the caller already read it.
pub(crate) fn apply_concentrated_hlp_recovery(
    market: &Market,
    asset_in: MarketAsset,
    start: IntegratedCurveState,
    start_price_e18: Option<u128>,
    quote: &mut ConcentratedIntegratedAmmQuote,
) -> Result<()> {
    let target_asset = asset_in.opposite();
    let vault = match target_asset {
        MarketAsset::Base => &market.base_hlp_vault,
        MarketAsset::Quote => &market.quote_hlp_vault,
    };
    if vault.hlp_supply == 0 || vault.srlp_shares == 0 || vault.debt_shares == 0 || vault.flash_collateral_debit > 0 {
        return Ok(());
    }
    let supply = market.base_side.shares.srlp_supply;
    require_eq!(supply, market.quote_side.shares.srlp_supply, ErrorCode::BrokenInvariant);
    require!(supply > 0, ErrorCode::SupplyUnderflow);

    // The same claim definition as the vault's debt endpoint: its funded srLP
    // share of the curve reserve plus its own unpaid receivable. A live/supply
    // share counts unrealized interest owned by others and dilutes with
    // unrelated liquidity changes, which showed a false funding gap.
    let canonical_opposite_claim = hlp_full_underlying_amount(market, target_asset, asset_in)?;
    let actual_debt = u64::try_from(Debt::shares_to_debt(
        vault.debt_shares,
        match target_asset {
            MarketAsset::Base => market.debt.quote_borrow_index_nad,
            MarketAsset::Quote => market.debt.base_borrow_index_nad,
        },
    )?)
    .map_err(|_| ErrorCode::DebtMathOverflow)?;
    let (target_equity_nad, target_reserve_nad, opposite_reserve_nad) = match target_asset {
        MarketAsset::Base => (start.base_hlp_equity, start.ordinary_base, start.ordinary_quote),
        MarketAsset::Quote => (start.quote_hlp_equity, start.ordinary_quote, start.ordinary_base),
    };
    let target_equity = market.denormalize_amount_floor(target_equity_nad, market.side(target_asset).asset_decimals)?;
    let target_reserve =
        market.denormalize_amount_floor(target_reserve_nad, market.side(target_asset).asset_decimals)?;
    let ordinary_opposite_reserve =
        market.denormalize_amount_floor(opposite_reserve_nad, market.side(asset_in).asset_decimals)?;

    // Gross hLP yield is already a holder liability in the current ledger.
    // Until the net-yield checkpoint is introduced, none of it may be spent
    // here; the recovery bonus is therefore funded solely by hLP equity.
    // Convert the matched input at the executable marginal price at the start
    // of the swap. On a concentrated curve the reserve ratio is not the price;
    // off centre it overstated the target paid per unit of input. The
    // opposite-side equivalent rounds up, so the bonus never rounds up.
    let spot = match start_price_e18 {
        Some(price) => Some(price),
        None => market.current_concentrated_spot_price_e18()?,
    };
    let (target_per_opposite_num, target_per_opposite_den) = match spot {
        Some(price) if price > 0 && target_reserve > 0 => {
            let opposite_nad = match target_asset {
                MarketAsset::Base => Price::value_at(target_reserve_nad, price, Rounding::Up)?,
                MarketAsset::Quote => Price::amount_for(target_reserve_nad, price, Rounding::Up)?,
            };
            let opposite = market.denormalize_amount_ceil(opposite_nad, market.side(asset_in).asset_decimals)?;
            (target_reserve, opposite)
        }
        _ => (target_reserve, ordinary_opposite_reserve),
    };
    // A gap an external write-off opened is not funding drift; the next
    // rebuild closes it at the vault's cost, so no trader is paid for it. Nor
    // is a gap that rounding leaves: after a push an atom of it can be worth a
    // real part of the vault.
    let recovery = quote_hlp_recovery(
        actual_debt,
        canonical_opposite_claim,
        vault
            .write_off_recovery_exempt
            .saturating_add(hlp_rounding_atoms(market, asset_in)?),
        quote.fee.amount_in_for_quote,
        target_equity,
        target_per_opposite_num,
        target_per_opposite_den,
    )?;
    let bonus_output = recovery.bonus_output;
    quote.recovery = HlpRecoveryBreakdown {
        target_asset: target_asset.code(),
        funding_gap: recovery.funding_gap,
        matched_input: recovery.matched_input,
        bonus_output,
        discount_bps: recovery.discount_bps,
        critical: recovery.critical,
    };
    if bonus_output == 0 {
        return Ok(());
    }
    let effective_bonus_nad =
        market.normalize_amount(bonus_output as u128, market.side(target_asset).asset_decimals)?;
    apply_hlp_recovery_bonus(
        start,
        &mut quote.integrated,
        target_asset == MarketAsset::Base,
        effective_bonus_nad,
    )?;
    quote.amount_out = quote
        .amount_out
        .checked_add(bonus_output)
        .ok_or(ErrorCode::ReserveOverflow)?;
    quote.gross_amount_out = quote
        .gross_amount_out
        .checked_add(bonus_output)
        .ok_or(ErrorCode::ReserveOverflow)?;
    quote.fee.gross_amount_out = quote.gross_amount_out;
    Ok(())
}

/// Identity-bound terminal settlement for an hLP whose indexed funding debt
/// has consumed all of its marked collateral. The vault's srLP ownership is
/// retired first; junior absorbs principal loss before senior and unpaid funding
/// interest is canceled. Borrowed-asset cash limits the caller bounty and the
/// protocol share of the funding paid; it never refuses the close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HlpTerminalWaterfallPlan {
    target_asset: MarketAsset,
    expected_curve_revision: u64,
    expected_srlp_supply: u64,
    expected_srlp_shares: u64,
    expected_debt_shares: u128,
    expected_debt_principal: u64,
    expected_target_hlp_live: u64,
    expected_borrowed_hlp_live: u64,
    expected_held_interest: (u64, u64),
    held_use: crate::transitions::HeldInterestUse,
    debt: u64,
    reference_recovery_in_borrowed: u64,
    /// The vault's claims and the sale value of its target claim, for the
    /// in-kind remainder a solvent wind-down returns to its holders.
    borrowed_claim: u64,
    target_claim: u64,
    sale_output: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HlpTerminalWaterfallReceipt {
    pub target_asset: MarketAsset,
    pub srlp_burn_amount: u64,
    pub debt_closed: u64,
    pub interest_paid: u64,
    /// Protocol share of `interest_paid`, awaiting booking.
    pub protocol_paid: u64,
    /// Caller reward already debited from pool cash; the caller transfer is
    /// the instruction's.
    pub caller_bounty: u64,
    pub socialized_loss: u64,
    pub interest_canceled: u64,
    pub remaining_hlp_supply: u64,
    /// The surviving vault's rebuild, for the handler to apply to the vaults'
    /// srLP accounts.
    pub rebuild: Option<[HlpRebalanceReceipt; 2]>,
}

/// Burning the closed vault's srLP spreads its claims over the remaining srLP,
/// the surviving vault's included, while its borrowed leg and the loss leave
/// the pool in the survivor's own asset; the survivor is rebuilt here at the
/// mark, as the next swap would. Where the other srLP cannot pay that
/// rebuild, swaps could no longer price the market; where the loss leaves an
/// interest deficit, the curve winds down. The cash-free close is then refused
/// while a flash close could run on cash (`flash_can_run`), so the vault closes
/// by flash, where a buyer pays the borrowed asset; otherwise it closes as it
/// always did, so some close always runs. A survivor the close leaves with
/// negative equity freezes, as a swap would freeze it. A market already in a
/// deficit winds down as before.
#[inline(never)]
fn settle_after_terminal_close(
    market: &mut Market,
    wiped_before: bool,
    flash_can_run: bool,
) -> Result<Option<[HlpRebalanceReceipt; 2]>> {
    if wiped_before {
        return Ok(None);
    }
    if market.curve_wiped() {
        require!(!flash_can_run, ErrorCode::HlpCloseNeedsFlash);
        return Ok(None);
    }
    if market.integrated_curve_state_nad().is_err() {
        market.freeze_negative_hlp_vaults()?;
        if market.integrated_curve_state_nad().is_err() {
            require!(!flash_can_run, ErrorCode::HlpCloseNeedsFlash);
            return Ok(None);
        }
    }
    if !market.hlp_residual_pending()? {
        return Ok(None);
    }
    market.rebuild_hlp_vaults().map(Some)
}

impl HlpTerminalWaterfallPlan {
    pub(crate) fn target_asset(self) -> MarketAsset {
        self.target_asset
    }

    /// Returns `remainder` (borrowed-asset value at the close's sale price)
    /// to the retired cohort in kind: the pool keeps the borrowed claim
    /// first, then just enough of the target claim at the sale's average
    /// price. Both returned parts come out of the vault's own srLP share and
    /// stay in `credited`, so nothing else moves.
    #[inline(never)]
    fn return_wind_down_remainder(self, market: &mut Market, remainder: u64) -> Result<()> {
        if remainder == 0 {
            return Ok(());
        }
        let total = self
            .borrowed_claim
            .checked_add(self.sale_output)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let kept = total.checked_sub(remainder).ok_or(ErrorCode::BrokenInvariant)?;
        let (borrowed, target) = if self.borrowed_claim >= kept {
            (self.borrowed_claim - kept, self.target_claim)
        } else {
            let needed = kept - self.borrowed_claim;
            let used = u64::try_from(mul_div_ceil_u128(
                u128::from(needed),
                u128::from(self.target_claim),
                u128::from(self.sale_output),
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?;
            (0, self.target_claim.saturating_sub(used))
        };
        for (asset, amount) in [(self.target_asset.opposite(), borrowed), (self.target_asset, target)] {
            if amount == 0 {
                continue;
            }
            market.credit_hlp_terminal_surplus(self.target_asset, asset, amount)?;
        }
        Ok(())
    }

    /// Recovery pays principal first, then funding interest; the rest of the
    /// interest is canceled and, with the principal shortfall and the caller
    /// bounty paid from pool cash, absorbed junior first.
    pub(crate) fn consume(self, market: &mut Market, max_socialized_loss: u64) -> Result<HlpTerminalWaterfallReceipt> {
        let wiped_before = market.curve_wiped();
        // The flash close's own cash test, on the same claims.
        let flash_can_run = market.side(self.target_asset).reserves.cash_reserve >= self.target_claim;
        let mut receipt = self.consume_waterfall(market, max_socialized_loss)?;
        receipt.rebuild = settle_after_terminal_close(market, wiped_before, flash_can_run)?;
        market.assert_virtual_reserve_invariant(MarketAsset::Base)?;
        market.assert_virtual_reserve_invariant(MarketAsset::Quote)?;
        Ok(receipt)
    }

    // The waterfall ends at the loss rebase. Only consume may finalize a close.
    fn consume_waterfall(self, market: &mut Market, max_socialized_loss: u64) -> Result<HlpTerminalWaterfallReceipt> {
        let pricing_point = market.pricing_point_before_loss()?;
        require_eq!(
            market.curve_revision,
            self.expected_curve_revision,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.base_side.shares.srlp_supply,
            self.expected_srlp_supply,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.quote_side.shares.srlp_supply,
            self.expected_srlp_supply,
            ErrorCode::BrokenInvariant
        );
        let vault = match self.target_asset {
            MarketAsset::Base => &market.base_hlp_vault,
            MarketAsset::Quote => &market.quote_hlp_vault,
        };
        require_eq!(vault.srlp_shares, self.expected_srlp_shares, ErrorCode::BrokenInvariant);
        require_eq!(vault.debt_shares, self.expected_debt_shares, ErrorCode::BrokenInvariant);
        require_eq!(
            vault.debt_principal,
            self.expected_debt_principal,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            vault.hlp_live_reserve(self.target_asset),
            self.expected_target_hlp_live,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            vault.hlp_live_reserve(self.target_asset.opposite()),
            self.expected_borrowed_hlp_live,
            ErrorCode::BrokenInvariant
        );
        require!(
            vault.held_interest(self.target_asset) == self.expected_held_interest,
            ErrorCode::BrokenInvariant
        );
        let remaining_hlp_supply = vault.hlp_supply;

        let loss = crate::state::LiquidationLossAllocation::quote(
            self.expected_debt_principal.min(self.debt),
            self.debt,
            self.reference_recovery_in_borrowed,
        )?;
        // Principal alone fails fast; the full debit is checked below.
        require_gte!(
            max_socialized_loss,
            loss.principal_written_off,
            ErrorCode::LiquidationSocializationExceeded
        );
        let borrowed_asset = self.target_asset.opposite();
        let interest_paid = loss.interest_paid;
        // The backstop never fails on cash. The caller bounty is paid first
        // and capped at the borrowed asset's cash, so the close stays worth
        // calling while that asset is fully lent; the protocol share then
        // takes what cash remains and the rest stays LP principal.
        let caller_bounty = u64::try_from(
            u128::from(interest_paid)
                .checked_mul(u128::from(crate::constants::HLP_TERMINAL_CALLER_BPS))
                .ok_or(ErrorCode::MarketMathOverflow)?
                / u128::from(crate::constants::BPS_DENOMINATOR),
        )
        .map_err(|_| ErrorCode::MarketMathOverflow)?
        .min(market.side(borrowed_asset).reserves.cash_reserve);
        market.base_side.shares.burn(self.expected_srlp_shares)?;
        market.quote_side.shares.burn(self.expected_srlp_shares)?;
        if self.expected_target_hlp_live > 0 {
            market.side_mut(self.target_asset).reserves.live_reserve = market
                .side(self.target_asset)
                .reserves
                .live_reserve
                .checked_sub(u128::from(self.expected_target_hlp_live))
                .ok_or(ErrorCode::ReserveUnderflow)?;
        }
        if self.expected_borrowed_hlp_live > 0 {
            market.side_mut(borrowed_asset).reserves.live_reserve = market
                .side(borrowed_asset)
                .reserves
                .live_reserve
                .checked_sub(u128::from(self.expected_borrowed_hlp_live))
                .ok_or(ErrorCode::ReserveUnderflow)?;
        }
        // The bounty leaves pool cash for the caller transfer.
        market.side_mut(borrowed_asset).debit_reserve(caller_bounty, true)?;
        let settlement = market.settle_funding_interest(
            borrowed_asset,
            interest_paid,
            loss.interest_canceled,
            crate::transitions::ProtocolCash::IfCashAllows,
        )?;

        let vault = match self.target_asset {
            MarketAsset::Base => &mut market.base_hlp_vault,
            MarketAsset::Quote => &mut market.quote_hlp_vault,
        };
        vault.srlp_shares = 0;
        vault.base_hlp_live_reserve = 0;
        vault.quote_hlp_live_reserve = 0;
        vault.debt_shares = 0;
        vault.debt_principal = 0;
        vault.residual_exposure = 0;
        vault.last_nav_nad = 0;
        vault.cached_settlement_price_e18 = 0;
        vault.funding_apr_ema_nad = 0;
        vault.funding_apr_ema_last_slot = 0;
        vault.terminal_settled = true;

        market.settle_held_hlp_interest(self.target_asset, self.held_use)?;
        market.clear_frozen_hlp(self.target_asset)?;
        // A solvent wind-down: the recovery covers the debt, the holders'
        // remainder pays the caller bounty, and the rest goes back to them.
        let holders_bounty = caller_bounty.min(loss.surplus);
        self.return_wind_down_remainder(market, loss.surplus - holders_bounty)?;
        // The cap bounds the whole waterfall debit: principal, the LP share of
        // canceled interest and any bounty the holders' remainder left unpaid.
        let socialized_loss = loss
            .principal_written_off
            .checked_add(settlement.lp_loss)
            .and_then(|value| value.checked_add(caller_bounty - holders_bounty))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require_gte!(
            max_socialized_loss,
            socialized_loss,
            ErrorCode::LiquidationSocializationExceeded
        );
        market.require_no_loss_in_hlp_flash(socialized_loss)?;
        market.absorb_funded_credit_loss(borrowed_asset, socialized_loss)?;
        market.rebase_concentrated_curve_after_terminal_hlp_loss(pricing_point)?;
        Ok(HlpTerminalWaterfallReceipt {
            rebuild: None,
            target_asset: self.target_asset,
            srlp_burn_amount: self.expected_srlp_shares,
            debt_closed: self.debt,
            interest_paid,
            protocol_paid: settlement.protocol_paid,
            caller_bounty,
            socialized_loss,
            interest_canceled: loss.interest_canceled,
            remaining_hlp_supply,
        })
    }
}

impl Market {
    /// Canonical terminal hLP health mark in raw borrowed-asset atoms.
    /// This linear symmetric-EMA value controls eligibility only. Native
    /// execution separately applies the EMA curve, settlement depth and fees.
    pub(crate) fn hlp_ema_collateral_value_in_borrowed(
        &self,
        target_asset: MarketAsset,
        target_claim: u64,
        borrowed_claim: u64,
        observation_slot: Option<u64>,
    ) -> Result<u64> {
        let borrowed_asset = target_asset.opposite();
        // Refresh the stored observation to the current slot without persisting
        // it. Terminal eligibility and the EMA execution quote must see the
        // same time-adjusted symmetric EMA; otherwise an old snapshot can keep
        // a recovered vault liquidatable (or delay a newly insolvent close).
        let risk = match observation_slot {
            Some(slot) => self.current_risk_at_slot(slot)?,
            None => self.risk,
        };
        let ema = match target_asset {
            MarketAsset::Base => risk.base_price_ema_e18,
            MarketAsset::Quote => risk.quote_price_ema_e18,
        };
        require!(ema > 0, ErrorCode::InvalidSettlementPrice);
        let normalized_target =
            self.normalize_amount(u128::from(target_claim), self.side(target_asset).asset_decimals)?;
        let target_value = Price::value_at(normalized_target, ema, Rounding::Down)?;
        let target_value_in_borrowed =
            self.denormalize_amount_floor(target_value, self.side(borrowed_asset).asset_decimals)?;
        borrowed_claim
            .checked_add(target_value_in_borrowed)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    pub(crate) fn hlp_terminally_closed(&self, target_asset: MarketAsset) -> bool {
        let vault = match target_asset {
            MarketAsset::Base => self.base_hlp_vault,
            MarketAsset::Quote => self.quote_hlp_vault,
        };
        vault.srlp_shares == 0
            && vault.last_nav_nad == 0
            && vault.debt_shares == 0
            && vault.debt_principal == 0
            && vault.base_hlp_live_reserve == 0
            && vault.quote_hlp_live_reserve == 0
    }

    /// The terminal close's view of a vault: its target and borrowed srLP
    /// claims, their value in the borrowed asset at the terminal EMA mark,
    /// and its funding debt. No curve price is read.
    pub(crate) fn hlp_terminal_marks(
        &self,
        target_asset: MarketAsset,
        observation_slot: Option<u64>,
    ) -> Result<(u64, u64, u64, u64)> {
        let vault = match target_asset {
            MarketAsset::Base => self.base_hlp_vault,
            MarketAsset::Quote => self.quote_hlp_vault,
        };
        let target_claim = hlp_full_underlying_amount(self, target_asset, target_asset)?;
        let borrowed_asset = target_asset.opposite();
        let borrowed_claim = hlp_full_underlying_amount(self, target_asset, borrowed_asset)?;
        let value =
            self.hlp_ema_collateral_value_in_borrowed(target_asset, target_claim, borrowed_claim, observation_slot)?;
        let debt = u64::try_from(Debt::shares_to_debt(
            vault.debt_shares,
            self.debt.borrow_index(borrowed_asset),
        )?)
        .map_err(|_| ErrorCode::DebtMathOverflow)?;
        Ok((target_claim, borrowed_claim, value, debt))
    }

    /// With an interest deficit no curve prices a vault, so none freezes on
    /// its spot NAV. A vault the terminal close would accept (EMA collateral
    /// no longer covering its funding debt) is frozen here instead, so its
    /// new interest is held for its creditors. It needs no pricing offsets:
    /// the market never trades again.
    pub(crate) fn freeze_ema_insolvent_hlp_vaults(&mut self, current_slot: u64) -> Result<()> {
        for (target, bit) in [(MarketAsset::Base, 1), (MarketAsset::Quote, 2)] {
            let vault = match target {
                MarketAsset::Base => self.base_hlp_vault,
                MarketAsset::Quote => self.quote_hlp_vault,
            };
            if self.hlp_frozen(target) || vault.hlp_supply == 0 || vault.srlp_shares == 0 || vault.debt_shares == 0 {
                continue;
            }
            let (_, _, value, debt) = self.hlp_terminal_marks(target, Some(current_slot))?;
            if debt >= value {
                self.amm.frozen_hlp_mask |= bit;
            }
        }
        Ok(())
    }

    pub(crate) fn prepare_terminal_hlp_waterfall(
        &mut self,
        target_asset: MarketAsset,
        current_slot: u64,
        current_unix_timestamp: i64,
        protocol_fee_bps: u16,
    ) -> Result<HlpTerminalWaterfallPlan> {
        self.require_hlp_flash_idle(target_asset)?;
        checkpoint_hlp_yield_from_srlp(self, target_asset)?;
        let vault = match target_asset {
            MarketAsset::Base => self.base_hlp_vault,
            MarketAsset::Quote => self.quote_hlp_vault,
        };
        // With an interest deficit no curve prices an ordinary exit, so any
        // vault may be wound down here, solvent or not (product decision
        // 2026-11-17); otherwise only an insolvent one closes.
        let wind_down = self.curve_wiped();
        require!(
            vault.hlp_supply > 0 && vault.srlp_shares > 0 && (vault.debt_shares > 0 || wind_down),
            ErrorCode::HlpNotLiquidatable
        );
        // The native close settles the borrowed-asset debt with target
        // inventory the pool keeps and drops the vault's synthetic borrowed
        // backing. On a borrowed asset with a deficit that would grow the
        // deficit, solvent vault or not, so such a vault closes through the
        // flash settlement, where the buyer pays the borrowed asset.
        require!(
            self.side(target_asset.opposite()).fees.ledger.deficit == 0,
            ErrorCode::InterestDeficit
        );
        let supply = self.base_side.shares.srlp_supply;
        require_eq!(supply, self.quote_side.shares.srlp_supply, ErrorCode::BrokenInvariant);
        require!(supply > 0, ErrorCode::SupplyUnderflow);
        let (target_claim, borrowed_claim, eligibility_value_in_borrowed, debt) =
            self.hlp_terminal_marks(target_asset, Some(current_slot))?;
        require!(
            wind_down || debt >= eligibility_value_in_borrowed,
            ErrorCode::HlpNotLiquidatable
        );
        // The native close uses the same EMA-price, settlement-depth and full-fee
        // curve as other internal emergency liquidations. Live spot determines
        // neither this recovery amount nor the resulting loss allocation.
        let reference_swap_output = if target_claim == 0 {
            0
        } else {
            crate::transitions::amm::SwapRequest {
                current_slot,
                current_unix_timestamp,
                asset_in: target_asset,
                reserve_credit: target_claim,
                protocol_fee_bps,
            }
            .ema_liquidation_output(self, &mut None, &mut Default::default())?
        };
        // Interest the frozen vault held for its creditors covers what the
        // sale leaves unrecovered; the rest goes to its holders.
        let sale_recovery = borrowed_claim
            .checked_add(reference_swap_output)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let held_use = self.plan_held_hlp_interest(target_asset, debt.saturating_sub(sale_recovery), current_slot)?;
        let reference_recovery_in_borrowed = sale_recovery
            .checked_add(held_use.value)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(HlpTerminalWaterfallPlan {
            target_asset,
            expected_curve_revision: self.curve_revision,
            expected_srlp_supply: supply,
            expected_srlp_shares: vault.srlp_shares,
            expected_debt_shares: vault.debt_shares,
            expected_debt_principal: vault.debt_principal,
            expected_target_hlp_live: vault.hlp_live_reserve(target_asset),
            expected_borrowed_hlp_live: vault.hlp_live_reserve(target_asset.opposite()),
            expected_held_interest: vault.held_interest(target_asset),
            held_use,
            debt,
            reference_recovery_in_borrowed,
            borrowed_claim,
            target_claim,
            sale_output: reference_swap_output,
        })
    }
}

/// Rebuilds the exact one-sided hLP endpoint around an already materialized
/// ordinary reserve point. Liquidation uses this after a socialized reserve
/// haircut so the loss cannot be overwritten by the pre-loss swap plan.
pub(crate) fn prepare_concentrated_hlp_transition_at_current_state(
    market: &Market,
) -> Result<ConcentratedHlpTransition> {
    let price_e18 = current_hlp_curve_prices(market)?.base_in_quote_e18();
    prepare_concentrated_hlp_transition_from_end(market, market.integrated_curve_state_nad()?, true, price_e18, 0, 0)
}

pub(crate) fn prepare_concentrated_hlp_transition_from_end(
    market: &Market,
    end: IntegratedCurveState,
    preserve_current_ordinary_reserves: bool,
    end_price_e18: u128,
    base_output_rounding_carry: u64,
    quote_output_rounding_carry: u64,
) -> Result<ConcentratedHlpTransition> {
    require_eq!(
        market.base_side.shares.srlp_supply,
        market.quote_side.shares.srlp_supply,
        ErrorCode::BrokenInvariant
    );
    require_eq!(
        market.base_side.reserves.total_hlp_backing_inventory()?,
        0,
        ErrorCode::BrokenInvariant
    );
    require_eq!(
        market.quote_side.reserves.total_hlp_backing_inventory()?,
        0,
        ErrorCode::BrokenInvariant
    );
    let start_supply = market.base_side.shares.srlp_supply;
    // No hedge exists in an ordinary market. Keep the same checked settlement
    // receipt and reserve-identity validation without solving zero ownership
    // ratios and zero debts for both hLP vaults.
    if !market.has_active_hlp()
        && market.base_hlp_vault.srlp_shares == 0
        && market.quote_hlp_vault.srlp_shares == 0
        && market.base_hlp_vault.debt_shares == 0
        && market.quote_hlp_vault.debt_shares == 0
        && market.base_hlp_vault.debt_principal == 0
        && market.quote_hlp_vault.debt_principal == 0
        && market.amm.frozen_hlp_mask == 0
        && end.frozen_hlp_mask == 0
        && end.base_hlp_equity == 0
        && end.quote_hlp_equity == 0
        && end.base_hlp_quote_debt == 0
        && end.quote_hlp_base_debt == 0
    {
        require!(start_supply > 0, ErrorCode::SupplyUnderflow);
        let endpoint = integrated::materialized_hlp_endpoint(end)?;
        require!(
            endpoint.total_base > 0 && endpoint.total_quote > 0,
            ErrorCode::InsufficientLiquidity
        );
        let base = if preserve_current_ordinary_reserves {
            market.curve_reserve(MarketAsset::Base)?
        } else {
            market.denormalize_amount_floor(endpoint.total_base, market.base_side.asset_decimals)?
        };
        let quote = if preserve_current_ordinary_reserves {
            market.curve_reserve(MarketAsset::Quote)?
        } else {
            market.denormalize_amount_floor(endpoint.total_quote, market.quote_side.asset_decimals)?
        };
        let transition = ConcentratedHlpTransition {
            frozen_hlp_mask: 0,

            expected_curve_revision: market.curve_revision,
            expected_srlp_supply: start_supply,
            expected_base_srlp_shares: 0,
            expected_quote_srlp_shares: 0,
            expected_base_debt_shares: 0,
            expected_quote_debt_shares: 0,
            expected_base_debt_principal: 0,
            expected_quote_debt_principal: 0,
            expected_base_pricing_offset_nad: market.amm.hlp_funding_base_pricing_offset_nad,
            expected_quote_pricing_offset_nad: market.amm.hlp_funding_quote_pricing_offset_nad,
            final_base_pricing_offset_nad: end.base_pricing_offset_nad,
            final_quote_pricing_offset_nad: end.quote_pricing_offset_nad,
            final_srlp_supply: start_supply,
            pricing_translated: false,
            final_base_srlp_shares: 0,
            final_quote_srlp_shares: 0,
            final_base_debt_shares: 0,
            final_quote_debt_shares: 0,
            final_base_debt: 0,
            final_quote_debt: 0,
            final_base_hlp_live: 0,
            final_quote_hlp_live: 0,
            final_base_curve_reserve: base,
            final_quote_curve_reserve: quote,
            base_output_rounding_carry,
            quote_output_rounding_carry,
            base_interest_paid: 0,
            quote_interest_paid: 0,
            base_leftover: 0,
            quote_leftover: 0,
            base_forfeited: 0,
            quote_forfeited: 0,
            base_receipt: concentrated_hlp_receipt(MarketAsset::Base, 0, 0, 0, 0, 0, 0, start_supply)?,
            quote_receipt: concentrated_hlp_receipt(MarketAsset::Quote, 0, 0, 0, 0, 0, 0, start_supply)?,
        };
        return if end.base_pricing_offset_nad != 0 || end.quote_pricing_offset_nad != 0 {
            transition.with_pricing_point(
                market,
                end.reconstructed_curve_point()?
                    .ok_or(ErrorCode::InsufficientLiquidity)?,
            )
        } else {
            Ok(transition)
        };
    }
    let ordinary_supply = start_supply
        .checked_sub(market.base_hlp_vault.srlp_shares)
        .and_then(|value| value.checked_sub(market.quote_hlp_vault.srlp_shares))
        .ok_or(ErrorCode::BrokenInvariant)?;
    let frozen_mask = end.frozen_hlp_mask;
    require_eq!(frozen_mask, market.amm.frozen_hlp_mask, ErrorCode::BrokenInvariant);
    let static_supply = ordinary_supply
        .checked_add(if frozen_mask & 1 != 0 {
            market.base_hlp_vault.srlp_shares
        } else {
            0
        })
        .and_then(|value| {
            value.checked_add(if frozen_mask & 2 != 0 {
                market.quote_hlp_vault.srlp_shares
            } else {
                0
            })
        })
        .ok_or(ErrorCode::SupplyOverflow)?;
    let (book_base, book_quote) = end.book_ordinary()?;
    let (ownership_base, ownership_quote) = end.ownership_basis()?;
    let prices = hlp_curve_prices_from_base_price_e18(end_price_e18)?;
    let settle = |target, equity| {
        market.settle_hlp_equity(target, prices, equity, (ownership_base, ownership_quote), static_supply)
    };
    require!(
        static_supply > 0 && ownership_base > 0 && ownership_quote > 0,
        ErrorCode::InsufficientLiquidity
    );
    let base_vault = if frozen_mask & 1 != 0 {
        SettledHlp {
            srlp_shares: market.base_hlp_vault.srlp_shares,
            debt_shares: market.base_hlp_vault.debt_shares,
            ..SettledHlp::default()
        }
    } else {
        settle(MarketAsset::Base, end.base_hlp_equity)?
    };
    let quote_vault = if frozen_mask & 2 != 0 {
        SettledHlp {
            srlp_shares: market.quote_hlp_vault.srlp_shares,
            debt_shares: market.quote_hlp_vault.debt_shares,
            ..SettledHlp::default()
        }
    } else {
        settle(MarketAsset::Quote, end.quote_hlp_equity)?
    };
    // A frozen vault's shares are part of the static supply.
    let total_srlp_supply = [(1, base_vault), (2, quote_vault)]
        .into_iter()
        .filter(|(bit, _)| frozen_mask & bit == 0)
        .try_fold(static_supply, |total, (_, vault)| total.checked_add(vault.srlp_shares))
        .ok_or(ErrorCode::SupplyOverflow)?;

    let current_base_debt = u64::try_from(Debt::shares_to_debt(
        market.base_hlp_vault.debt_shares,
        market.debt.quote_borrow_index_nad,
    )?)
    .map_err(|_| ErrorCode::DebtMathOverflow)?;
    let current_quote_debt = u64::try_from(Debt::shares_to_debt(
        market.quote_hlp_vault.debt_shares,
        market.debt.base_borrow_index_nad,
    )?)
    .map_err(|_| ErrorCode::DebtMathOverflow)?;
    // Every rebuild settles the whole funding an active vault owes.
    let base_interest_paid = if frozen_mask & 1 != 0 {
        0
    } else {
        current_base_debt.saturating_sub(market.base_hlp_vault.debt_principal)
    };
    let quote_interest_paid = if frozen_mask & 2 != 0 {
        0
    } else {
        current_quote_debt.saturating_sub(market.quote_hlp_vault.debt_principal)
    };

    // Both branches work in curve coordinates (`curve_reserve`), which
    // already exclude credited interest and the protocol's unpaid share.
    let (base_non_debt_reserve, quote_non_debt_reserve) = if preserve_current_ordinary_reserves {
        // Changing hLP ownership/debt around an already materialized reserve
        // point must not create or destroy ordinary backing.
        let old_base_hlp_live =
            u64::try_from(market.hlp_live_reserve(MarketAsset::Base)?).map_err(|_| ErrorCode::ReserveOverflow)?;
        let old_quote_hlp_live =
            u64::try_from(market.hlp_live_reserve(MarketAsset::Quote)?).map_err(|_| ErrorCode::ReserveOverflow)?;
        (
            u128::from(market.curve_reserve(MarketAsset::Base)?)
                .checked_sub(u128::from(old_base_hlp_live))
                .and_then(|value| value.checked_sub(u128::from(quote_interest_paid)))
                .ok_or(ErrorCode::ReserveUnderflow)?,
            u128::from(market.curve_reserve(MarketAsset::Quote)?)
                .checked_sub(u128::from(old_quote_hlp_live))
                .and_then(|value| value.checked_sub(u128::from(base_interest_paid)))
                .ok_or(ErrorCode::ReserveUnderflow)?,
        )
    } else {
        // A quoted swap has not materialized its endpoint yet, so reconstruct
        // the exact post-swap live reserves from the quoted ordinary point.
        let ordinary_base = market.denormalize_amount_floor(book_base, market.base_side.asset_decimals)?;
        let ordinary_quote = market.denormalize_amount_floor(book_quote, market.quote_side.asset_decimals)?;
        let base_equity = market.denormalize_amount_floor(end.base_hlp_equity, market.base_side.asset_decimals)?;
        let quote_equity = market.denormalize_amount_floor(end.quote_hlp_equity, market.quote_side.asset_decimals)?;
        let base = ordinary_base
            .checked_add(base_equity)
            .ok_or(ErrorCode::ReserveUnderflow)?;
        let quote = ordinary_quote
            .checked_add(quote_equity)
            .ok_or(ErrorCode::ReserveUnderflow)?;
        (u128::from(base), u128::from(quote))
    };
    let (final_base_debt_shares, final_base_debt) = if frozen_mask & 1 != 0 {
        (base_vault.debt_shares, current_base_debt)
    } else {
        (base_vault.debt_shares, base_vault.debt)
    };
    let (final_quote_debt_shares, final_quote_debt) = if frozen_mask & 2 != 0 {
        (quote_vault.debt_shares, current_quote_debt)
    } else {
        (quote_vault.debt_shares, quote_vault.debt)
    };
    let final_base_hlp_live = if frozen_mask & 1 != 0 {
        market.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote)
    } else {
        final_base_debt
    };
    let final_quote_hlp_live = if frozen_mask & 2 != 0 {
        market.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base)
    } else {
        final_quote_debt
    };
    // Under the debug flag, print the reconstruction's own inputs. The
    // identity's two sides disagree in the ordinary (non-debt) portion, and
    // separating the quoted ordinary reserve from the quoted hLP equity says
    // which of them carries the gap — and whether it tracks trade size, which
    // would make it solver error, or hLP debt, which would make it accounting.
    #[cfg(feature = "debug-hlp-drift")]
    msg!(
        "hlp-recon base_non_debt={} quote_non_debt={} preserve={}",
        base_non_debt_reserve,
        quote_non_debt_reserve,
        preserve_current_ordinary_reserves,
    );

    let final_base_curve_reserve = u64::try_from(
        base_non_debt_reserve
            .checked_sub(u128::from(base_vault.leftover))
            .ok_or(ErrorCode::ReserveUnderflow)?
            .checked_add(u128::from(final_quote_hlp_live))
            .ok_or(ErrorCode::ReserveOverflow)?,
    )
    .map_err(|_| ErrorCode::ReserveOverflow)?;
    let final_quote_curve_reserve = u64::try_from(
        quote_non_debt_reserve
            .checked_sub(u128::from(quote_vault.leftover))
            .ok_or(ErrorCode::ReserveUnderflow)?
            .checked_add(u128::from(final_base_hlp_live))
            .ok_or(ErrorCode::ReserveOverflow)?,
    )
    .map_err(|_| ErrorCode::ReserveOverflow)?;

    let base_receipt = concentrated_hlp_receipt(
        MarketAsset::Base,
        market.base_hlp_vault.srlp_shares,
        base_vault.srlp_shares,
        current_base_debt,
        final_base_debt,
        base_interest_paid,
        end.base_hlp_equity,
        start_supply,
    )?;
    let quote_receipt = concentrated_hlp_receipt(
        MarketAsset::Quote,
        market.quote_hlp_vault.srlp_shares,
        quote_vault.srlp_shares,
        current_quote_debt,
        final_quote_debt,
        quote_interest_paid,
        end.quote_hlp_equity,
        start_supply,
    )?;

    let transition = ConcentratedHlpTransition {
        frozen_hlp_mask: frozen_mask,

        expected_curve_revision: market.curve_revision,
        expected_srlp_supply: start_supply,
        expected_base_srlp_shares: market.base_hlp_vault.srlp_shares,
        expected_quote_srlp_shares: market.quote_hlp_vault.srlp_shares,
        expected_base_debt_shares: market.base_hlp_vault.debt_shares,
        expected_quote_debt_shares: market.quote_hlp_vault.debt_shares,
        expected_base_debt_principal: market.base_hlp_vault.debt_principal,
        expected_quote_debt_principal: market.quote_hlp_vault.debt_principal,
        expected_base_pricing_offset_nad: market.amm.hlp_funding_base_pricing_offset_nad,
        expected_quote_pricing_offset_nad: market.amm.hlp_funding_quote_pricing_offset_nad,
        final_base_pricing_offset_nad: end.base_pricing_offset_nad,
        final_quote_pricing_offset_nad: end.quote_pricing_offset_nad,
        final_srlp_supply: total_srlp_supply,
        pricing_translated: false,
        final_base_srlp_shares: base_vault.srlp_shares,
        final_quote_srlp_shares: quote_vault.srlp_shares,
        final_base_debt_shares,
        final_quote_debt_shares,
        final_base_debt,
        final_quote_debt,
        final_base_hlp_live,
        final_quote_hlp_live,
        final_base_curve_reserve,
        final_quote_curve_reserve,
        base_output_rounding_carry,
        quote_output_rounding_carry,
        base_interest_paid,
        quote_interest_paid,
        base_leftover: base_vault.leftover,
        quote_leftover: quote_vault.leftover,
        base_forfeited: base_vault.forfeited,
        quote_forfeited: quote_vault.forfeited,
        base_receipt,
        quote_receipt,
    };
    if base_interest_paid > 0
        || quote_interest_paid > 0
        || end.base_pricing_offset_nad != 0
        || end.quote_pricing_offset_nad != 0
    {
        transition.with_pricing_point(
            market,
            end.reconstructed_curve_point()?
                .ok_or(ErrorCode::InsufficientLiquidity)?,
        )
    } else {
        Ok(transition)
    }
}

impl ConcentratedHlpTransition {
    /// Price the final point at `point` (the pre-payment spot), scaled down
    /// its price ray so it never exceeds the final inventory: paid funding is
    /// never priced as reserve the pool still holds.
    fn with_pricing_point(
        mut self,
        market: &Market,
        point: crate::transitions::amm::ConcentratedCurvePoint,
    ) -> Result<Self> {
        let inventory = self.final_inventory_point_nad(market)?;
        self.pricing_translated = true;
        let point = point.within_inventory(inventory)?;
        (self.final_base_pricing_offset_nad, self.final_quote_pricing_offset_nad) =
            crate::transitions::amm::pricing_offsets_within(point, inventory)?;
        Ok(self)
    }

    /// The endpoint a trade is priced against: for the plan built from
    /// `end`, the spot-preserving point before any funding payment scales it
    /// into inventory.
    pub(crate) fn trade_pricing_point_nad(
        &self,
        market: &Market,
        end: IntegratedCurveState,
    ) -> Result<crate::transitions::amm::ConcentratedCurvePoint> {
        if self.pricing_translated {
            end.reconstructed_curve_point()?
                .ok_or_else(|| ErrorCode::InsufficientLiquidity.into())
        } else {
            self.final_ordinary_point_nad(market)
        }
    }

    pub(crate) fn has_forfeiture(&self) -> bool {
        self.base_forfeited > 0 || self.quote_forfeited > 0
    }

    /// Whether consuming this plan pays hLP funding out of reserve cash.
    pub(crate) fn pays_funding(&self) -> bool {
        self.base_interest_paid > 0 || self.quote_interest_paid > 0
    }

    pub(crate) fn final_ordinary_point_nad(
        &self,
        market: &Market,
    ) -> Result<crate::transitions::amm::ConcentratedCurvePoint> {
        self.final_inventory_point_nad(market)?
            .shifted(self.final_base_pricing_offset_nad, self.final_quote_pricing_offset_nad)
    }

    /// The ordinary inventory this plan leaves. Its point is priced from it
    /// with the plan's own remainder only: the market's remainder was fitted
    /// to the inventory before the plan, and the vaults' rebuild can leave
    /// less inventory than either remainder, so neither is applied to it on
    /// the way to the fit.
    fn final_inventory_point_nad(&self, market: &Market) -> Result<crate::transitions::amm::ConcentratedCurvePoint> {
        use crate::transitions::amm::{CurveReservesNad, HlpCurveBasis};
        let basis = HlpCurveBasis::from_inventory(
            CurveReservesNad {
                base: market.normalize_amount(
                    u128::from(self.final_base_curve_reserve) + u128::from(self.base_output_rounding_carry),
                    market.base_side.asset_decimals,
                )?,
                quote: market.normalize_amount(
                    u128::from(self.final_quote_curve_reserve) + u128::from(self.quote_output_rounding_carry),
                    market.quote_side.asset_decimals,
                )?,
            },
            self.final_srlp_supply,
            self.final_base_srlp_shares,
            self.final_quote_srlp_shares,
            market.normalize_amount(u128::from(self.final_base_hlp_live), market.quote_side.asset_decimals)?,
            market.normalize_amount(u128::from(self.final_quote_hlp_live), market.base_side.asset_decimals)?,
        )?;
        market.frozen_adjusted_inventory(&basis)
    }

    /// Reserve cash each side needs for this plan's funding payments (only
    /// their protocol share leaves cash) and `amount_out` on the output side.
    /// `public` is a public interest settlement `(paid, removed)` in the
    /// output asset that the operation applies first, so the funding share is
    /// computed on the ledger it leaves.
    pub(crate) fn interest_cash_floors(
        &self,
        market: &Market,
        asset_in: MarketAsset,
        amount_out: u64,
        public: Option<(u64, u128)>,
    ) -> Result<SwapCashFloors> {
        let mut floors = SwapCashFloors::default();
        for (asset, paid) in [
            (MarketAsset::Base, self.quote_interest_paid),
            (MarketAsset::Quote, self.base_interest_paid),
        ] {
            let output = asset_in == asset.opposite();
            let out = if output { amount_out } else { 0 };
            let mut ledger = market.side(asset).fees.ledger;
            if let (true, Some((public_paid, public_removed))) = (output, public) {
                ledger.settle(crate::transitions::InterestSource::Public, public_removed, public_paid)?;
            }
            let floor = ledger.protocol_share(paid)?.saturating_add(out);
            match asset {
                MarketAsset::Base => floors.base = floor,
                MarketAsset::Quote => floors.quote = floor,
            }
        }
        Ok(floors)
    }

    /// Applies the plan and hands each vault's leftover to its holders.
    /// `protocol` decides how each funding payment's protocol share leaves
    /// cash: `IfCashAllows` only when a spot swap applies its prepared plan.
    pub(crate) fn consume(
        &self,
        market: &mut Market,
        protocol: crate::transitions::ProtocolCash,
    ) -> Result<(HlpRebalanceReceipt, HlpRebalanceReceipt)> {
        let receipts = self.apply(market, protocol)?;
        market.publish_hlp_leftovers()?;
        Ok(receipts)
    }

    /// `consume` for a trade whose settlement still has a debt to write off.
    /// The written-off debt has left the debt ledger but not the live reserve,
    /// so the virtual reserve identity holds only once the caller has booked
    /// the loss.
    pub(crate) fn consume_before_write_off(
        &self,
        market: &mut Market,
        protocol: crate::transitions::ProtocolCash,
    ) -> Result<(HlpRebalanceReceipt, HlpRebalanceReceipt)> {
        let receipts = self.install(market, protocol)?;
        market.publish_hlp_leftovers()?;
        Ok(receipts)
    }

    /// `consume`, but each leftover waits in its vault: an entry mints first,
    /// so the entrant holds its part of what its own deposit left over.
    fn apply(
        &self,
        market: &mut Market,
        protocol: crate::transitions::ProtocolCash,
    ) -> Result<(HlpRebalanceReceipt, HlpRebalanceReceipt)> {
        let receipts = self.install(market, protocol)?;
        market.assert_virtual_reserve_invariant(MarketAsset::Base)?;
        market.assert_virtual_reserve_invariant(MarketAsset::Quote)?;
        Ok(receipts)
    }

    fn install(
        &self,
        market: &mut Market,
        protocol: crate::transitions::ProtocolCash,
    ) -> Result<(HlpRebalanceReceipt, HlpRebalanceReceipt)> {
        let pricing_point = if self.pays_funding()
            || self.has_forfeiture()
            || self.final_base_pricing_offset_nad != 0
            || self.final_quote_pricing_offset_nad != 0
        {
            Some(self.final_ordinary_point_nad(market)?)
        } else {
            None
        };
        require_eq!(
            self.expected_base_pricing_offset_nad,
            market.amm.hlp_funding_base_pricing_offset_nad,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            self.expected_quote_pricing_offset_nad,
            market.amm.hlp_funding_quote_pricing_offset_nad,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.amm.frozen_hlp_mask,
            self.frozen_hlp_mask,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.curve_revision,
            self.expected_curve_revision,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.base_side.shares.srlp_supply,
            self.expected_srlp_supply,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.quote_side.shares.srlp_supply,
            self.expected_srlp_supply,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.base_hlp_vault.srlp_shares,
            self.expected_base_srlp_shares,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.quote_hlp_vault.srlp_shares,
            self.expected_quote_srlp_shares,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.base_hlp_vault.debt_shares,
            self.expected_base_debt_shares,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.quote_hlp_vault.debt_shares,
            self.expected_quote_debt_shares,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.base_hlp_vault.debt_principal,
            self.expected_base_debt_principal,
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            market.quote_hlp_vault.debt_principal,
            self.expected_quote_debt_principal,
            ErrorCode::BrokenInvariant
        );

        let mut base_receipt = self.base_receipt;
        let mut quote_receipt = self.quote_receipt;
        // The protocol's share of a payment that cash cannot pay stays in LP
        // principal, beside the reserves the plan expects.
        let (mut base_forgone, mut quote_forgone) = (0, 0);
        if self.quote_interest_paid > 0 {
            let due = market.base_side.fees.ledger.protocol_share(self.quote_interest_paid)?;
            quote_receipt.protocol_paid = market
                .settle_funding_interest(MarketAsset::Base, self.quote_interest_paid, 0, protocol)?
                .protocol_paid;
            base_forgone = due.saturating_sub(quote_receipt.protocol_paid);
        }
        if self.base_interest_paid > 0 {
            let due = market.quote_side.fees.ledger.protocol_share(self.base_interest_paid)?;
            base_receipt.protocol_paid = market
                .settle_funding_interest(MarketAsset::Quote, self.base_interest_paid, 0, protocol)?
                .protocol_paid;
            quote_forgone = due.saturating_sub(base_receipt.protocol_paid);
        }
        market.hold_hlp_leftover(MarketAsset::Base, self.base_leftover)?;
        market.hold_hlp_leftover(MarketAsset::Quote, self.quote_leftover)?;
        let old_base_hlp_live = market.hlp_live_reserve(MarketAsset::Base)?;
        let old_quote_hlp_live = market.hlp_live_reserve(MarketAsset::Quote)?;
        let identity_base_live = market
            .base_side
            .reserves
            .live_reserve
            .checked_sub(old_base_hlp_live)
            .and_then(|value| value.checked_add(self.final_quote_hlp_live as u128))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let identity_quote_live = market
            .quote_side
            .reserves
            .live_reserve
            .checked_sub(old_quote_hlp_live)
            .and_then(|value| value.checked_add(self.final_base_hlp_live as u128))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        // The quoted endpoint is in curve coordinates. Convert the raw
        // live-reserve identity with the ledger as it stands after the
        // funding settlement above; leverage may have settled public interest
        // between quote and consume.
        let base_curve_exclusion = market.curve_exclusion(MarketAsset::Base)?;
        let quote_curve_exclusion = market.curve_exclusion(MarketAsset::Quote)?;
        let to_curve = |live: u128, exclusion: i128| -> Result<u128> {
            i128::try_from(live)
                .ok()
                .and_then(|value| value.checked_sub(exclusion))
                .and_then(|value| u128::try_from(value).ok())
                .ok_or_else(|| ErrorCode::BrokenInvariant.into())
        };
        let identity_base_curve_reserve = to_curve(identity_base_live, base_curve_exclusion)?;
        let identity_quote_curve_reserve = to_curve(identity_quote_live, quote_curve_exclusion)?;
        // The quoted ordinary output, each target equity, and the reconstructed
        // opposite debt are independently floored to raw atoms. Remove only
        // the output floor carry certified from the frozen curve quote; the
        // remaining reserve reconciliation still has a three-atom limit.
        const MAX_CONCENTRATED_HLP_LIVE_DUST_ATOMS: u128 = 3;
        // Under `debug-hlp-drift`, report the curve-domain distance before
        // deciding on it, alongside the public-interest terms removed from the
        // raw live reserves.
        #[cfg(feature = "debug-hlp-drift")]
        {
            msg!(
                "hlp-drift base={} quote={} base_paid={} quote_paid={} final_base_debt={} final_quote_debt={}",
                identity_base_curve_reserve as i128 - self.final_base_curve_reserve as i128,
                identity_quote_curve_reserve as i128 - self.final_quote_curve_reserve as i128,
                self.base_interest_paid,
                self.quote_interest_paid,
                self.final_base_debt,
                self.final_quote_debt,
            );
            // The individual terms, so the drift can be attributed rather than
            // only observed. The identity is built from the stored reserves
            // and the transition's reconstruction from the quoted endpoint;
            // printing both sides says which one moved.
            msg!(
                "hlp-terms base_live={} quote_live={} old_base_hlp={} old_quote_hlp={} base_exclusion={} quote_exclusion={} final_base_curve={} final_quote_curve={}",
                market.base_side.reserves.live_reserve,
                market.quote_side.reserves.live_reserve,
                old_base_hlp_live,
                old_quote_hlp_live,
                base_curve_exclusion,
                quote_curve_exclusion,
                self.final_base_curve_reserve,
                self.final_quote_curve_reserve,
            );
        }
        require!(
            identity_base_curve_reserve.abs_diff(
                u128::from(self.final_base_curve_reserve)
                    + u128::from(self.base_output_rounding_carry)
                    + u128::from(base_forgone)
            ) <= MAX_CONCENTRATED_HLP_LIVE_DUST_ATOMS
                && identity_quote_curve_reserve.abs_diff(
                    u128::from(self.final_quote_curve_reserve)
                        + u128::from(self.quote_output_rounding_carry)
                        + u128::from(quote_forgone)
                ) <= MAX_CONCENTRATED_HLP_LIVE_DUST_ATOMS,
            ErrorCode::BrokenInvariant
        );
        market.base_side.shares.srlp_supply = self.final_srlp_supply;
        market.quote_side.shares.srlp_supply = self.final_srlp_supply;
        market.base_hlp_vault.srlp_shares = self.final_base_srlp_shares;
        market.amm.hlp_funding_base_pricing_offset_nad = self.final_base_pricing_offset_nad;
        market.amm.hlp_funding_quote_pricing_offset_nad = self.final_quote_pricing_offset_nad;
        market.quote_hlp_vault.srlp_shares = self.final_quote_srlp_shares;
        market.checkpoint_curve_depth_per_share()?;
        market.base_hlp_vault.debt_shares = self.final_base_debt_shares;
        market.quote_hlp_vault.debt_shares = self.final_quote_debt_shares;
        if self.frozen_hlp_mask & 1 == 0 {
            market.base_hlp_vault.debt_principal = self.final_base_hlp_live;
        }
        if self.frozen_hlp_mask & 2 == 0 {
            market.quote_hlp_vault.debt_principal = self.final_quote_hlp_live;
        }
        market.base_hlp_vault.base_hlp_live_reserve = 0;
        market.base_hlp_vault.quote_hlp_live_reserve = self.final_base_hlp_live;
        market.quote_hlp_vault.base_hlp_live_reserve = self.final_quote_hlp_live;
        market.quote_hlp_vault.quote_hlp_live_reserve = 0;
        market.base_side.reserves.live_reserve = identity_base_live;
        market.quote_side.reserves.live_reserve = identity_quote_live;
        // Use only the cash remaining after ordinary settlements. No IOU
        // survives the rebuild. Keep the pre-payment spot on the new inventory.
        market.base_side.pay_hlp_forfeiture(self.base_forfeited)?;
        market.quote_side.pay_hlp_forfeiture(self.quote_forfeited)?;
        if let Some(point) = pricing_point {
            market.preserve_hlp_pricing_point(point)?;
        }
        if self.frozen_hlp_mask & 1 == 0 {
            market.base_hlp_vault.last_nav_nad = self.base_receipt.nav_nad;
            market.base_hlp_vault.residual_exposure = 0;
        }
        if self.frozen_hlp_mask & 2 == 0 {
            market.quote_hlp_vault.last_nav_nad = self.quote_receipt.nav_nad;
            market.quote_hlp_vault.residual_exposure = 0;
        }
        // An active vault's installed debt is its principal; recognition
        // absorbs any rounding atom.
        market.recognize_interest(MarketAsset::Base)?;
        market.recognize_interest(MarketAsset::Quote)?;
        Ok((base_receipt, quote_receipt))
    }
}

impl Market {
    pub fn deposit_single_sided(
        &mut self,
        target_asset: MarketAsset,
        deposit_amount: u64,
        min_hlp_amount: u64,
    ) -> Result<SingleSidedLiquidityReceipt> {
        let market = self;
        market.require_no_interest_deficit()?;
        market.require_hlp_flash_idle(target_asset)?;
        market.require_hlp_flash_idle(target_asset.opposite())?;
        require!(!market.hlp_frozen(target_asset), ErrorCode::HlpSettlementUnavailable);
        require!(deposit_amount > 0, ErrorCode::AmountZero);
        // Freeze all existing claims before changing either vault's ownership.
        // The same canonical endpoint used by swaps settles accrued funding
        // and matches indexed debt to the actual rounded srLP inventory.
        let pre_prices = current_hlp_curve_prices(market)?;
        let mut before = [None, None];
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            if market.hlp_frozen(asset) {
                continue;
            }
            let vault = if asset == MarketAsset::Base {
                &market.base_hlp_vault
            } else {
                &market.quote_hlp_vault
            };
            if asset != target_asset && vault.hlp_supply == 0 && vault.srlp_shares == 0 && vault.debt_shares == 0 {
                continue;
            }
            before[asset.code() as usize] = Some((
                vault.principal_supply()?,
                vault.cached_settlement_price_e18,
                current_hlp_entry_state_with_prices(market, asset, pre_prices)?,
            ));
        }
        let supply_before = match target_asset {
            MarketAsset::Base => market.base_hlp_vault.principal_supply()?,
            MarketAsset::Quote => market.quote_hlp_vault.principal_supply()?,
        };
        // Swaps can round a dust cohort down to nothing while its receipts
        // stay outstanding, and only an explicit settlement rotates a cohort.
        // Priced against a NAV of zero, every entry would revert and the side
        // would stay blocked. The deposit restarts such a vault as a first
        // deposit instead; the dust receipts keep a claim of about their own
        // count in atoms. A terminally settled cohort still rotates, and the
        // dust may be at most one ten-thousandth of the deposit.
        let restart = {
            let vault = match target_asset {
                MarketAsset::Base => &market.base_hlp_vault,
                MarketAsset::Quote => &market.quote_hlp_vault,
            };
            supply_before > 0 && !vault.terminal_settled && vault.holds_nothing()
        };
        require!(
            !restart || u128::from(supply_before) * HLP_DUST_RESTART_DEPOSIT_MULTIPLE <= u128::from(deposit_amount),
            ErrorCode::HlpFirstDepositTooSmall
        );
        if restart {
            let vault = match target_asset {
                MarketAsset::Base => &mut market.base_hlp_vault,
                MarketAsset::Quote => &mut market.quote_hlp_vault,
            };
            // As when the last receipt burns: nothing stale gates the new cohort.
            vault.forfeited_hlp_supply = 0;
            vault.funding_apr_ema_nad = 0;
            vault.funding_apr_ema_last_slot = 0;
            if let Some(entry) = before[target_asset.code() as usize].as_mut() {
                entry.0 = 0;
            }
        }
        let nav_before = hlp_nav_bounds(market, target_asset, pre_prices)?;
        checkpoint_hlp_yield_from_srlp(market, MarketAsset::Base)?;
        checkpoint_hlp_yield_from_srlp(market, MarketAsset::Quote)?;
        // The vault's new srLP is minted against curve reserves, which exclude
        // retained surcharge awaiting a recenter. That bucket belongs to the
        // holders of record, so the entry pays the slice its new srLP will
        // claim into the bucket, which returns it pro rata when deployed. The
        // backing buys only the target side, so the slice is
        // bucket / (target reserve + bucket) of the deposit.
        let bucket_premium = match market.protected_recenter_value(target_asset, false)? {
            Some((reserve_value, bucket_value)) => u64::try_from(mul_div_ceil_u128(
                u128::from(deposit_amount),
                bucket_value,
                reserve_value
                    .checked_add(bucket_value)
                    .ok_or(ErrorCode::MarketMathOverflow)?,
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?,
            None => 0,
        };
        let rounding = market.entry_rounding(target_asset, pre_prices)?;
        let backing_amount = deposit_amount
            .checked_sub(bucket_premium)
            .ok_or(ErrorCode::MarketMathOverflow)?
            .saturating_sub(rounding.total());
        require!(
            backing_amount > 0,
            if supply_before == 0 || restart {
                ErrorCode::HlpFirstDepositTooSmall
            } else {
                ErrorCode::AmountZero
            }
        );
        market.pay_settlement_rounding(target_asset, rounding)?;
        // The premium buys the entry's share of the bucket, so all of it is
        // locked there, past the bucket's cap if need be: crediting any of it
        // to one side's reserve would move the price.
        market.lock_protected_recenter_reserve(target_asset, bucket_premium)?;
        let mut end = market.integrated_curve_state_nad()?;
        let value = market.normalize_amount(backing_amount as u128, market.side(target_asset).asset_decimals)?;
        let equity = match target_asset {
            MarketAsset::Base => &mut end.base_hlp_equity,
            MarketAsset::Quote => &mut end.quote_hlp_equity,
        };
        *equity = equity.checked_add(value).ok_or(ErrorCode::MarketMathOverflow)?;
        market.side_mut(target_asset).credit_reserve(backing_amount, true)?;
        let transition =
            prepare_concentrated_hlp_transition_from_end(market, end, false, pre_prices.base_in_quote_e18(), 0, 0)?;
        let principal_before = [
            market.quote_hlp_vault.debt_principal,
            market.base_hlp_vault.debt_principal,
        ];
        let (base_rebalance, quote_rebalance) = transition.apply(market, crate::transitions::ProtocolCash::Required)?;
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let principal_after = match asset {
                MarketAsset::Base => market.quote_hlp_vault.debt_principal,
                MarketAsset::Quote => market.base_hlp_vault.debt_principal,
            };
            if principal_after > principal_before[asset.code() as usize] {
                require_gte!(
                    market.side(asset).reserves.cash_reserve as u128,
                    market.hlp_funding_debt(asset)?,
                    ErrorCode::InsufficientBorrowHeadroom
                );
            }
        }
        // The first mint establishes token units. Later mints use actual
        // economic NAV at the frozen pre-entry mark.
        if supply_before == 0 || restart {
            match target_asset {
                MarketAsset::Base => market.base_hlp_vault.mint_hlp(deposit_amount)?,
                MarketAsset::Quote => market.quote_hlp_vault.mint_hlp(deposit_amount)?,
            }
        }
        // The leftover is the vault's too, and reaches the holders below.
        let leftover = match target_asset {
            MarketAsset::Base => transition.base_leftover,
            MarketAsset::Quote => transition.quote_leftover,
        };
        let leftover = market
            .normalize_amount(u128::from(leftover), market.side(target_asset).asset_decimals)?
            .checked_mul(hlp_exact_nav_precision(market)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let nav_after = hlp_nav_bounds(market, target_asset, pre_prices)?;
        let hlp_amount = if supply_before == 0 || restart {
            // The first cohort must borrow. One whose borrowed claim rounds
            // below a debt atom owns srLP without a hedge, and a dust cohort
            // costs its depositor most of the deposit. Receipts backed by
            // zero value would also price every later entry against zero NAV
            // and reject it.
            let first_debt_shares = match target_asset {
                MarketAsset::Base => market.base_hlp_vault.debt_shares,
                MarketAsset::Quote => market.quote_hlp_vault.debt_shares,
            };
            require!(first_debt_shares > 0, ErrorCode::HlpFirstDepositTooSmall);
            require!(nav_after.0 > 0 || leftover > 0, ErrorCode::AmountZero);
            deposit_amount
        } else {
            require!(nav_before.0 > 0, ErrorCode::MarketMathOverflow);
            let amount = hlp_repeat_mint(
                market,
                target_asset,
                pre_prices,
                nav_before.1,
                nav_after,
                leftover,
                value,
            )?;
            require!(amount > 0, ErrorCode::AmountZero);
            match target_asset {
                MarketAsset::Base => market.base_hlp_vault.mint_hlp(amount)?,
                MarketAsset::Quote => market.quote_hlp_vault.mint_hlp(amount)?,
            }
            amount
        };
        market.publish_hlp_leftovers()?;
        require_gte!(hlp_amount, min_hlp_amount, ErrorCode::SlippageExceeded);
        let post_prices = current_hlp_curve_prices(market)?;
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let Some((old_supply, reference, pre_entry)) = before[asset.code() as usize] else {
                continue;
            };
            let post_entry = current_hlp_entry_state_with_prices(market, asset, post_prices)?;
            require!(
                matches!(
                    post_entry.disposition,
                    HlpEntryDisposition::Settled | HlpEntryDisposition::ControllerGranularityLimited
                ),
                ErrorCode::HlpSettlementUnavailable
            );
            let vault = if asset == MarketAsset::Base {
                &market.base_hlp_vault
            } else {
                &market.quote_hlp_vault
            };
            let new_supply = vault.principal_supply()?;
            // A settled vault moved by whole-atom rounding at most, wherever it
            // started. One that settlement could not finish must already have
            // been too coarse to rebalance, and may not end any worse.
            if old_supply > 0 && post_entry.disposition != HlpEntryDisposition::Settled {
                let pre_residual = pre_entry.residual_exposure.unsigned_abs();
                let post_residual = post_entry.residual_exposure.unsigned_abs();
                require!(
                    pre_entry.disposition == HlpEntryDisposition::ControllerGranularityLimited
                        && post_entry.nav_nad >= pre_entry.nav_nad
                        && post_residual <= pre_residual
                        && post_entry.residual_exposure.is_negative() == pre_entry.residual_exposure.is_negative()
                        && ratio_lte_full_width(post_residual, post_entry.nav_nad, pre_residual, pre_entry.nav_nad)?
                        && ratio_lte_full_width(post_residual, new_supply as u128, pre_residual, old_supply as u128)?
                        && ratio_lte_full_width(
                            pre_entry.nav_nad,
                            old_supply as u128,
                            post_entry.nav_nad,
                            new_supply as u128,
                        )?,
                    ErrorCode::HlpSettlementUnavailable
                );
            }
            let vault = if asset == MarketAsset::Base {
                &mut market.base_hlp_vault
            } else {
                &mut market.quote_hlp_vault
            };
            vault.last_nav_nad = post_entry.nav_nad;
            vault.residual_exposure = post_entry.residual_exposure;
            vault.cached_settlement_price_e18 = if old_supply == 0 || post_entry.residual_exposure == 0 {
                post_prices.base_in_quote_e18()
            } else {
                reference
            };
        }
        let hlp_supply = if target_asset == MarketAsset::Base {
            market.base_hlp_vault.hlp_supply
        } else {
            market.quote_hlp_vault.hlp_supply
        };
        let rebalances = [base_rebalance, quote_rebalance];
        let own = rebalances[target_asset.code() as usize];
        market.assert_virtual_reserve_invariant(MarketAsset::Base)?;
        market.assert_virtual_reserve_invariant(MarketAsset::Quote)?;
        Ok(SingleSidedLiquidityReceipt {
            deposit_amount,
            borrowed_amount: (own.debt_delta + i128::from(own.interest_paid)).max(0) as u64,
            srlp_amount: own.srlp_mint_amount,
            hlp_amount,
            hlp_supply,
            rebalances,
            ..SingleSidedLiquidityReceipt::default()
        })
    }

    /// Exact principal-only close quote for an hLP tranche. Separately
    /// claimable swap-fee and lending-interest yield is intentionally excluded
    /// from Stop Loss semantics and remains owned by the token holder.
    pub fn quote_hlp_withdrawal(&self, target_asset: MarketAsset, hlp_amount: u64) -> Result<u64> {
        require!(hlp_amount > 0, ErrorCode::AmountZero);
        if self.hlp_terminally_closed(target_asset) {
            return Ok(0);
        }
        let vault = match target_asset {
            MarketAsset::Base => &self.base_hlp_vault,
            MarketAsset::Quote => &self.quote_hlp_vault,
        };
        let (redeemed, supply) = vault.exit_principal_shares(hlp_amount)?;
        let srlp = proportional(vault.srlp_shares, redeemed, supply)?;
        let target_redeemed = hlp_underlying_for_srlp(self, target_asset, srlp)?;
        let borrowed_asset = target_asset.opposite();
        let borrowed_redeemed = hlp_underlying_for_srlp(self, borrowed_asset, srlp)?;
        let debt_shares = hlp_exit_debt_shares(
            vault.debt_shares,
            redeemed,
            supply,
            self.debt.borrow_index(borrowed_asset),
        )?;
        let debt_repaid = hlp_exit_debt_repaid(vault.debt_shares, debt_shares, self.debt.borrow_index(borrowed_asset))?;
        let gross = settled_close_target_amount(self, target_asset, target_redeemed, borrowed_redeemed, debt_repaid)?;
        proportional(gross, hlp_amount, redeemed)
    }

    /// Withdrawable principal NAV per hLP token in NAD. hLP token decimals
    /// equal their target asset decimals, so the raw output/share ratio is
    /// dimensionless before applying the NAD scale.
    pub fn hlp_principal_nav_per_token_nad(&self, target_asset: MarketAsset, hlp_amount: u64) -> Result<u64> {
        let output = self.quote_hlp_withdrawal(target_asset, hlp_amount)?;
        let value = mul_div_u128(output as u128, NAD as u128, hlp_amount as u128)?;
        u64::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }

    /// The funding a vault holds to hedge `amount` of its target asset at the
    /// symmetric EMA price. A vault hedges on the pool's ownership basis: the
    /// priced curve plus what lies off it (the unpriced remainder of paid
    /// funding and a frozen vault's carve-outs). That difference is stored and
    /// no swap moves it, so it is carried from the curve's point at the spot
    /// price to its point at the EMA, where the basis's ratio sizes the hedge.
    /// A swap in the same transaction moves neither the EMA nor the carry; at
    /// an EMA equal to the spot price this is the deposit's own sizing.
    pub(crate) fn hlp_funding_at_ema(&self, target: MarketAsset, amount: u64) -> Result<u64> {
        let basis = self.hlp_basis_at_ema(target)?;
        self.hlp_funding_on_basis(target, amount, basis)
    }

    /// The ownership basis `hlp_funding_at_ema` sizes a hedge on, as
    /// `(target, borrowed)` reserves in market amount units.
    pub(crate) fn hlp_basis_at_ema(&self, target: MarketAsset) -> Result<(u128, u128)> {
        if self.oracle.policy.lambda_bps > 0 {
            // An oracle-guided market: an oracle report moves its price
            // without moving reserves, which the curve's geometry would
            // magnify. Count the deposit at its value at the symmetric EMA
            // price instead (decided with the user, 2026-12-24).
            let price = match target {
                MarketAsset::Base => self.risk.base_price_ema_e18,
                MarketAsset::Quote => self.risk.quote_price_ema_e18,
            };
            require!(price > 0, ErrorCode::InvalidSettlementPrice);
            return Ok((crate::constants::PRICE_SCALE, price));
        }
        let ema = self.risk.base_price_ema_e18;
        let cache = self.amm.concentrated_curve_cache;
        let geometry = cache.geometry()?;
        let spot = self
            .current_concentrated_spot_price_e18()?
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        let at_spot = geometry.point_at_price_e18_prevalidated(spot, cache.tail_liquidity)?;
        let at_ema = geometry.point_at_price_e18_prevalidated(ema, cache.tail_liquidity)?;
        let (basis_base, basis_quote) = self.integrated_curve_state_nad()?.ownership_basis()?;
        let carry = |ema: u128, basis: u128, spot: u128| -> Result<u128> {
            let signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
            let value = signed(ema)?
                .checked_add(signed(basis)?)
                .and_then(|value| value.checked_sub(signed(spot).ok()?))
                .ok_or(ErrorCode::MarketMathOverflow)?;
            u128::try_from(value).map_err(|_| ErrorCode::InsufficientLiquidity.into())
        };
        let base = carry(at_ema.base_reserve, basis_base, at_spot.base_reserve)?;
        let quote = carry(at_ema.quote_reserve, basis_quote, at_spot.quote_reserve)?;
        let (target_reserve, borrowed_reserve) = match target {
            MarketAsset::Base => (base, quote),
            MarketAsset::Quote => (quote, base),
        };
        require!(target_reserve > 0, ErrorCode::InsufficientLiquidity);
        Ok((target_reserve, borrowed_reserve))
    }

    /// The funding a hedge of `amount` takes on `basis` (see `hlp_basis_at_ema`).
    pub(crate) fn hlp_funding_on_basis(&self, target: MarketAsset, amount: u64, basis: (u128, u128)) -> Result<u64> {
        let (target_reserve, borrowed_reserve) = basis;
        let amount_nad = self.normalize_amount(u128::from(amount), self.side(target).asset_decimals)?;
        let funding_nad = mul_div_u128(amount_nad, borrowed_reserve, target_reserve)?;
        self.denormalize_amount_floor(funding_nad, self.side(target.opposite()).asset_decimals)
    }

    /// The day's hLP funding limit for deposits into `target`'s vault: a share
    /// of the borrowed asset's borrow depth, as for the borrow limit.
    pub(crate) fn hlp_daily_funding_limit(&self, target: MarketAsset) -> Result<u64> {
        self.daily_limit_for_side(target.opposite(), self.hlp_funding_limit.max_daily_bps)
    }

    /// Frees the day's capacity an hLP exit's payout carries, at the measure a
    /// deposit counts. Run on the final curve, as the count is. An exit never
    /// fails on it: without a price to measure at, the capacity drains with
    /// time instead.
    pub(crate) fn release_hlp_exit_funding(&mut self, target: MarketAsset, payout: u64) {
        let freed = self.hlp_funding_at_ema(target, payout).unwrap_or(0);
        self.hlp_funding_limit
            .bucket_mut(target.opposite())
            .record_repayment(freed);
    }

    /// Counts an hLP deposit against the day's funding limit for the asset its
    /// vault borrows, on the final curve after the deposit, measured, like the borrow limit, on that asset's borrow
    /// depth. A deposit past it is refused. It counts the funding the deposit
    /// carries at the EMA price, and an exit frees the same measure of its
    /// payout, so a push around either moves nothing.
    /// `limit` is the day's limit sized on the pool before the deposit
    /// (`hlp_daily_funding_limit`), so a deposit does not change its own
    /// allowance and the deposit preview quotes it exactly.
    pub(crate) fn record_hlp_deposit_funding(
        &mut self,
        target: MarketAsset,
        deposit_credit: u64,
        slot: u64,
        limit: u64,
    ) -> Result<()> {
        let added = self.hlp_funding_at_ema(target, deposit_credit)?;
        if added == 0 {
            return Ok(());
        }
        let borrowed = target.opposite();
        let period_ms = self.hlp_funding_limit.risk.hlp_period_ms();
        let bucket = self.hlp_funding_limit.bucket_mut(borrowed);
        require_gte!(
            bucket.remaining(limit, slot, period_ms)?,
            added,
            ErrorCode::HlpDailyLimitExceeded
        );
        bucket.record_borrow(added, limit, slot, period_ms)
    }

    /// Settles all the funding the active vaults owe, as every swap does, with
    /// no trade: no tokens move and the price stays. An exit that runs it first
    /// repays its vault's debt from the vault's own claim, with no sale on the
    /// curve, which a thin ordinary inventory may not take. Returns each
    /// vault's rebalance, or none when nothing is owed.
    pub(crate) fn settle_hlp_funding(&mut self) -> Result<Option<[HlpRebalanceReceipt; 2]>> {
        if !self.hlp_funding_accrued()? {
            return Ok(None);
        }
        self.rebuild_hlp_vaults().map(Some)
    }

    /// An srLP entry or exit given the vaults' srLP accounts (`prefix`)
    /// settles a pending vault residual first, as the next swap would, so the
    /// move is priced pro rata and leaves no residual to settle at a later
    /// mark; a move that leaves one (an entry beside a held bucket) settles it
    /// after itself too. Without the accounts the move itself is refused while
    /// such a rebuild is needed (`ordinary_book_for_share_move`). Returns the
    /// rebuild for the handler to apply to the vaults' srLP accounts.
    pub(crate) fn rebuild_for_share_move(&mut self, prefix: bool) -> Result<Option<[HlpRebalanceReceipt; 2]>> {
        // A pending residual the next swap could settle: the move must not
        // price it. Where swaps cannot price the market (no book) there is no
        // rebuild to wait for, and moves are paid pro rata.
        if !prefix || !self.hlp_residual_pending()? || self.ordinary_book()?.is_none() {
            return Ok(None);
        }
        self.rebuild_hlp_vaults().map(Some)
    }

    /// Rebuilds the active vaults at the mark, as every swap does, with no
    /// trade: settles the funding they owe and any residual a write-off,
    /// close, bucket entry or release left. No tokens move and the price
    /// stays; the vaults' srLP mints and burns are the caller's to apply.
    pub(crate) fn rebuild_hlp_vaults(&mut self) -> Result<[HlpRebalanceReceipt; 2]> {
        checkpoint_hlp_yield_from_srlp(self, MarketAsset::Base)?;
        checkpoint_hlp_yield_from_srlp(self, MarketAsset::Quote)?;
        let plan = prepare_concentrated_hlp_transition_at_current_state(self)?;
        let (mut base, mut quote) = plan.consume(self, crate::transitions::ProtocolCash::IfCashAllows)?;
        // As after a swap's rebuild: the gap an external write-off opened is
        // closed, and a held bucket's pricing re-anchors.
        if !self.hlp_frozen(MarketAsset::Base) {
            self.base_hlp_vault.write_off_recovery_exempt = 0;
        }
        if !self.hlp_frozen(MarketAsset::Quote) {
            self.quote_hlp_vault.write_off_recovery_exempt = 0;
        }
        self.amm.bucket_price_anchor = false;
        if (plan.pays_funding() || plan.has_forfeiture()) && !self.curve_wiped() {
            // Paid funding kept the priced point, which can scale it down
            // after the curve was last fitted. Refit, so what follows (the
            // exit's quote and its risk observation) reads the final depth.
            let slot = Clock::get().map(|clock| clock.slot).unwrap_or(self.last_update_slot);
            self.checkpoint_amm_neutral_inventory_raw(slot, None)?;
        }
        self.complete_installed_hedge(self.last_update_slot, None, &mut base, &mut quote)?;
        Ok([base, quote])
    }

    /// An hLP exit keeps the price, like every LP exit: the priced point is
    /// `before`, scaled down its price ray only as far as the inventory left
    /// requires, and the rest of the inventory stays unpriced remainder. The
    /// exit's change to the ordinary inventory is off that ray whenever the
    /// vaults' hedge is stale (a write-off, flash close or terminal close left
    /// the rebuild to the next swap) or the exit pays funding; pricing it
    /// would move the price by a non-trade event. A scaled point is refitted
    /// here, so the vault's NAV and settlement price the exit records next
    /// read the curve the exit leaves.
    fn keep_hlp_exit_pricing_point(
        &mut self,
        before: crate::transitions::amm::ConcentratedCurvePoint,
        slot: u64,
    ) -> Result<()> {
        // A pool left with only the locked minimum is reset by its checkpoint.
        if self.curve_wiped() || self.base_side.shares.srlp_supply == MIN_LIQUIDITY {
            return Ok(());
        }
        self.preserve_hlp_pricing_point(before)?;
        if self.ordinary_curve_point_nad()? != before {
            self.checkpoint_amm_neutral_inventory_raw(slot, None)?;
        }
        Ok(())
    }

    pub fn withdraw_single_sided(
        &mut self,
        target_asset: MarketAsset,
        hlp_amount: u64,
    ) -> Result<SingleSidedLiquidityReceipt> {
        let market = self;
        market.require_hlp_flash_idle(target_asset)?;
        require!(hlp_amount > 0, ErrorCode::AmountZero);
        if market.hlp_terminally_closed(target_asset) {
            // Terminal hLP tokens represent no remaining principal. Burning
            // them must not depend on a later AMM/controller checkpoint;
            // already-accrued fee claims live in the separate yield account.
            let vault = match target_asset {
                MarketAsset::Base => &mut market.base_hlp_vault,
                MarketAsset::Quote => &mut market.quote_hlp_vault,
            };
            vault.burn_hlp(hlp_amount)?;
            if vault.hlp_supply == 0 {
                vault.last_nav_nad = 0;
                vault.cached_settlement_price_e18 = 0;
            }
            return Ok(SingleSidedLiquidityReceipt {
                hlp_amount,
                hlp_supply: vault.hlp_supply,
                ..SingleSidedLiquidityReceipt::default()
            });
        }
        // An exit is priced on the curve, and a market with an interest
        // deficit has none. Its EMA-insolvent vaults close through the
        // terminal waterfall, whose receipts then burn above.
        require!(!market.curve_wiped(), ErrorCode::InterestDeficit);
        // A negative-value cohort is a shared liability. An ordinary holder
        // cannot redeem its backing and leave the deficit with other holders.
        require!(!market.hlp_frozen(target_asset), ErrorCode::HlpSettlementUnavailable);
        let residual_exposure = match target_asset {
            MarketAsset::Base => market.base_hlp_vault.residual_exposure,
            MarketAsset::Quote => market.quote_hlp_vault.residual_exposure,
        };
        let settlement_reference_before = match target_asset {
            MarketAsset::Base => market.base_hlp_vault.cached_settlement_price_e18,
            MarketAsset::Quote => market.quote_hlp_vault.cached_settlement_price_e18,
        };
        // An exit burns the proportional hLP/srLP ownership and debt at the
        // current curve quote. A cached price from the last settlement must
        // not trap the owner after an ordinary trade moves the market; the
        // owner's token minimum and post-state cash/health checks still bind.
        checkpoint_hlp_yield_from_srlp(market, target_asset)?;
        let pricing_point_before = market.ordinary_curve_point_nad()?;
        let mut final_spot = None;
        let slot = Clock::get().map(|clock| clock.slot).unwrap_or(market.last_update_slot);
        let vault = match target_asset {
            MarketAsset::Base => &market.base_hlp_vault,
            MarketAsset::Quote => &market.quote_hlp_vault,
        };
        let (redeemed, supply) = vault.exit_principal_shares(hlp_amount)?;
        let mut receipt = match target_asset {
            MarketAsset::Base => {
                let srlp_amount = proportional(market.base_hlp_vault.srlp_shares, redeemed, supply)?;
                let quote_debt_shares = hlp_exit_debt_shares(
                    market.base_hlp_vault.debt_shares,
                    redeemed,
                    supply,
                    market.debt.quote_borrow_index_nad,
                )?;
                let base_out = hlp_underlying_for_srlp(market, MarketAsset::Base, srlp_amount)?;
                let quote_redeemed = hlp_underlying_for_srlp(market, MarketAsset::Quote, srlp_amount)?;
                let debt_repaid = hlp_exit_debt_repaid(
                    market.base_hlp_vault.debt_shares,
                    quote_debt_shares,
                    market.debt.quote_borrow_index_nad,
                )?;
                let base_hlp_live_debit = proportional(market.base_hlp_vault.base_hlp_live_reserve, redeemed, supply)?;
                let base_out =
                    settled_close_target_amount(market, MarketAsset::Base, base_out, quote_redeemed, debt_repaid)?;
                release_hlp_backing_inventory(market, MarketAsset::Base, redeemed, supply)?;
                let principal_before = market.base_hlp_vault.debt_principal;
                let debt_clearance = market
                    .base_hlp_vault
                    .clear_debt_repay(quote_debt_shares, market.debt.quote_borrow_index_nad)?;
                let quote_hlp_live_debit = borrowed_hlp_live_debit(
                    market.base_hlp_vault.quote_hlp_live_reserve,
                    principal_before,
                    market.base_hlp_vault.debt_principal,
                    redeemed == supply,
                );
                let interest_paid = debt_clearance.interest_paid;
                market.base_side.debit_reserve(base_out, true)?;
                debit_hlp_live_reserve(market, MarketAsset::Base, MarketAsset::Base, base_hlp_live_debit)?;
                debit_hlp_live_reserve(market, MarketAsset::Base, MarketAsset::Quote, quote_hlp_live_debit)?;
                market.base_side.shares.burn(srlp_amount)?;
                market.quote_side.shares.burn(srlp_amount)?;
                market.base_side.assert_share_backing()?;
                market.quote_side.assert_share_backing()?;
                market.base_hlp_vault.debit_srlp(srlp_amount)?;
                let protocol_paid = market
                    .settle_funding_interest(
                        MarketAsset::Quote,
                        interest_paid,
                        0,
                        // Exits stay live like swaps: a protocol share the
                        // borrowed-side cash cannot cover stays in LP principal.
                        crate::transitions::ProtocolCash::IfCashAllows,
                    )?
                    .protocol_paid;
                market.base_hlp_vault.burn_hlp(hlp_amount)?;
                market.keep_hlp_exit_pricing_point(pricing_point_before, slot)?;
                if market.base_hlp_vault.hlp_supply == 0 {
                    require_eq!(
                        market.base_side.reserves.base_hlp_backing_inventory,
                        0,
                        ErrorCode::BrokenInvariant
                    );
                    require_eq!(
                        market.quote_side.reserves.base_hlp_backing_inventory,
                        0,
                        ErrorCode::BrokenInvariant
                    );
                    market.base_hlp_vault.last_nav_nad = 0;
                    market.base_hlp_vault.cached_settlement_price_e18 = 0;
                } else {
                    let spot = market
                        .current_concentrated_spot_prices_e18()?
                        .ok_or(ErrorCode::BrokenInvariant)?;
                    let current_prices = hlp_curve_prices_from_base_price_e18(spot.base_e18)?;
                    final_spot = Some(spot);
                    market.base_hlp_vault.last_nav_nad =
                        hlp_nav_nad_with_prices(market, MarketAsset::Base, current_prices)?;
                    if residual_exposure == 0 {
                        market.base_hlp_vault.cached_settlement_price_e18 = current_prices.base_in_quote_e18();
                    } else {
                        market.base_hlp_vault.cached_settlement_price_e18 = settlement_reference_before;
                    }
                }
                SingleSidedLiquidityReceipt {
                    hlp_amount,
                    srlp_amount,
                    hlp_supply: market.base_hlp_vault.hlp_supply,
                    target_amount_out: base_out,
                    debt_repaid: debt_clearance.debt_reduced,
                    interest_paid,
                    protocol_paid,
                    ..SingleSidedLiquidityReceipt::default()
                }
            }
            MarketAsset::Quote => {
                let srlp_amount = proportional(market.quote_hlp_vault.srlp_shares, redeemed, supply)?;
                let base_debt_shares = hlp_exit_debt_shares(
                    market.quote_hlp_vault.debt_shares,
                    redeemed,
                    supply,
                    market.debt.base_borrow_index_nad,
                )?;
                let quote_out = hlp_underlying_for_srlp(market, MarketAsset::Quote, srlp_amount)?;
                let base_redeemed = hlp_underlying_for_srlp(market, MarketAsset::Base, srlp_amount)?;
                let debt_repaid = hlp_exit_debt_repaid(
                    market.quote_hlp_vault.debt_shares,
                    base_debt_shares,
                    market.debt.base_borrow_index_nad,
                )?;
                let quote_hlp_live_debit =
                    proportional(market.quote_hlp_vault.quote_hlp_live_reserve, redeemed, supply)?;
                let quote_out =
                    settled_close_target_amount(market, MarketAsset::Quote, quote_out, base_redeemed, debt_repaid)?;
                release_hlp_backing_inventory(market, MarketAsset::Quote, redeemed, supply)?;
                let principal_before = market.quote_hlp_vault.debt_principal;
                let debt_clearance = market
                    .quote_hlp_vault
                    .clear_debt_repay(base_debt_shares, market.debt.base_borrow_index_nad)?;
                let base_hlp_live_debit = borrowed_hlp_live_debit(
                    market.quote_hlp_vault.base_hlp_live_reserve,
                    principal_before,
                    market.quote_hlp_vault.debt_principal,
                    redeemed == supply,
                );
                let interest_paid = debt_clearance.interest_paid;
                market.quote_side.debit_reserve(quote_out, true)?;
                debit_hlp_live_reserve(market, MarketAsset::Quote, MarketAsset::Quote, quote_hlp_live_debit)?;
                debit_hlp_live_reserve(market, MarketAsset::Quote, MarketAsset::Base, base_hlp_live_debit)?;
                market.base_side.shares.burn(srlp_amount)?;
                market.quote_side.shares.burn(srlp_amount)?;
                market.base_side.assert_share_backing()?;
                market.quote_side.assert_share_backing()?;
                market.quote_hlp_vault.debit_srlp(srlp_amount)?;
                let protocol_paid = market
                    .settle_funding_interest(
                        MarketAsset::Base,
                        interest_paid,
                        0,
                        // Exits stay live like swaps: a protocol share the
                        // borrowed-side cash cannot cover stays in LP principal.
                        crate::transitions::ProtocolCash::IfCashAllows,
                    )?
                    .protocol_paid;
                market.quote_hlp_vault.burn_hlp(hlp_amount)?;
                market.keep_hlp_exit_pricing_point(pricing_point_before, slot)?;
                if market.quote_hlp_vault.hlp_supply == 0 {
                    require_eq!(
                        market.base_side.reserves.quote_hlp_backing_inventory,
                        0,
                        ErrorCode::BrokenInvariant
                    );
                    require_eq!(
                        market.quote_side.reserves.quote_hlp_backing_inventory,
                        0,
                        ErrorCode::BrokenInvariant
                    );
                    market.quote_hlp_vault.last_nav_nad = 0;
                    market.quote_hlp_vault.cached_settlement_price_e18 = 0;
                } else {
                    let spot = market
                        .current_concentrated_spot_prices_e18()?
                        .ok_or(ErrorCode::BrokenInvariant)?;
                    let current_prices = hlp_curve_prices_from_base_price_e18(spot.base_e18)?;
                    final_spot = Some(spot);
                    market.quote_hlp_vault.last_nav_nad =
                        hlp_nav_nad_with_prices(market, MarketAsset::Quote, current_prices)?;
                    if residual_exposure == 0 {
                        market.quote_hlp_vault.cached_settlement_price_e18 = current_prices.base_in_quote_e18();
                    } else {
                        market.quote_hlp_vault.cached_settlement_price_e18 = settlement_reference_before;
                    }
                }
                SingleSidedLiquidityReceipt {
                    hlp_amount,
                    srlp_amount,
                    hlp_supply: market.quote_hlp_vault.hlp_supply,
                    target_amount_out: quote_out,
                    debt_repaid: debt_clearance.debt_reduced,
                    interest_paid,
                    protocol_paid,
                    ..SingleSidedLiquidityReceipt::default()
                }
            }
        };
        if redeemed != hlp_amount {
            let holder_out = proportional(receipt.target_amount_out, hlp_amount, redeemed)?;
            receipt.forfeited_principal = receipt.target_amount_out - holder_out;
            receipt.target_amount_out = holder_out;
        }
        // Share-burn rounding in the debt clearance can leave an atom of
        // funding drift; recognition settles it.
        market.recognize_interest(target_asset.opposite())?;
        if let Some(spot) = final_spot {
            // NAV checkpointing changes no curve inputs. Share its exact price
            // with risk rather than evaluating the identical geometry twice.
            let curve_depth_nad = market
                .amm
                .concentrated_curve_cache
                .tail_liquidity
                .checked_add(market.amm.concentrated_curve_cache.concentrated_liquidity)
                .ok_or(ErrorCode::InvariantOverflow)?;
            market.observe_risk_from_concentrated_curve(spot, curve_depth_nad, slot)?;
            market.risk_revision = market.curve_revision;
        } else {
            market.refresh_risk()?;
        }
        // An exit is not gated on market health; the remaining LPs carry the
        // depth it removes (README, "LP exits and market health").
        market.assert_virtual_reserve_invariant(MarketAsset::Base)?;
        market.assert_virtual_reserve_invariant(MarketAsset::Quote)?;
        Ok(receipt)
    }
}

/// The borrowed-side hLP live reserve is the vault's funded debt principal:
/// every hLP transition stores one value into both. An exit debits it by the
/// principal it actually repaid (all of it on a full exit). Independently
/// floored proportional shares drift apart by an atom or two per exit, and a
/// few consecutive exits pushed the next swap past the live-reserve identity.
fn borrowed_hlp_live_debit(live: u64, principal_before: u64, principal_after: u64, full_exit: bool) -> u64 {
    if full_exit {
        live
    } else {
        principal_before.saturating_sub(principal_after).min(live)
    }
}

fn debit_hlp_live_reserve(
    market: &mut Market,
    target_asset: MarketAsset,
    reserve_asset: MarketAsset,
    amount: u64,
) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    market.side_mut(reserve_asset).debit_reserve(amount, false)?;
    match target_asset {
        MarketAsset::Base => market.base_hlp_vault.debit_hlp_live_reserve(reserve_asset, amount),
        MarketAsset::Quote => market.quote_hlp_vault.debit_hlp_live_reserve(reserve_asset, amount),
    }
}

fn release_hlp_backing_inventory(
    market: &mut Market,
    target_asset: MarketAsset,
    hlp_amount: u64,
    hlp_supply: u64,
) -> Result<()> {
    for reserve_asset in [MarketAsset::Base, MarketAsset::Quote] {
        let inventory = market.side(reserve_asset).reserves.hlp_backing_inventory(target_asset);
        let release = if hlp_amount == hlp_supply {
            inventory
        } else {
            proportional(inventory, hlp_amount, hlp_supply)?
        };
        if release > 0 {
            let side = market.side_mut(reserve_asset);
            side.reserves.debit_hlp_backing_inventory(target_asset, release)?;
            side.credit_reserve(release, true)?;
        }
    }
    Ok(())
}

fn settled_close_target_amount(
    market: &Market,
    target_asset: MarketAsset,
    target_redeemed: u64,
    borrowed_redeemed: u64,
    debt_repaid: u64,
) -> Result<u64> {
    if borrowed_redeemed == debt_repaid {
        return Ok(target_redeemed);
    }
    let start = market.ordinary_curve_point_nad()?;
    let geometry = market
        .current_concentrated_curve_geometry()?
        .ok_or(ErrorCode::BrokenInvariant)?;
    // On a positive-weight market the executable price is the oracle-bounded
    // mark, not the native curve's. The native price caps it in the pool's
    // favour, so an exit never converts its imbalance at a better price than
    // either one.
    let bounds = match market.bounded_curve()? {
        Some(curve) => Some(curve.price_bounds_e18(start)?),
        None => None,
    };
    let borrowed_asset = target_asset.opposite();
    let (borrowed_decimals, target_decimals) = (
        market.side(borrowed_asset).asset_decimals,
        market.side(target_asset).asset_decimals,
    );
    // The claim differs from the debt by the exit's part of its vault's
    // residual: what a write-off, close, share move or funding left since the
    // last rebuild. The next swap settles that residual with the other srLP
    // at the mark, with no price impact, so the exit settles its part the same
    // way and is paid what a dust swap first would pay it; the exchange leaves
    // the ordinary book as it was (the vault's equity at the mark leaves with
    // its part of the debt). Without an ordinary book (it would be negative on
    // an axis, and no rebuild could settle there either) the exit trades on
    // the curve, with its price impact.
    if market
        .integrated_curve_state_nad()
        .and_then(|state| state.book_ordinary())
        .is_ok()
    {
        let native = geometry.spot_price_e18_prevalidated(start)?;
        // The lower and the higher mark, each in the pool's favour where used.
        let (low, high) = bounds.map_or((native, native), |(low, high)| (low.min(native), high.max(native)));
        if borrowed_redeemed > debt_repaid {
            let surplus_nad =
                market.normalize_amount(u128::from(borrowed_redeemed - debt_repaid), borrowed_decimals)?;
            // Selling the surplus: the mark that yields less target.
            let target_nad = match borrowed_asset {
                MarketAsset::Base => Price::value_at(surplus_nad, low, Rounding::Down)?,
                MarketAsset::Quote => Price::amount_for(surplus_nad, high, Rounding::Down)?,
            };
            return target_redeemed
                .checked_add(market.denormalize_amount_floor(target_nad, target_decimals)?)
                .ok_or_else(|| ErrorCode::MarketMathOverflow.into());
        }
        let shortfall_nad = market.normalize_amount(u128::from(debt_repaid - borrowed_redeemed), borrowed_decimals)?;
        // Covering the shortfall: the mark that retains more target.
        let target_nad = match target_asset {
            MarketAsset::Base => Price::amount_for(shortfall_nad, low, Rounding::Up)?,
            MarketAsset::Quote => Price::value_at(shortfall_nad, high, Rounding::Up)?,
        };
        let target_retained = market.denormalize_amount_ceil(target_nad, target_decimals)?;
        require_gte!(target_redeemed, target_retained, ErrorCode::HlpSettlementUnavailable);
        return Ok(target_redeemed - target_retained);
    }
    if borrowed_redeemed > debt_repaid {
        let surplus_borrowed = borrowed_redeemed
            .checked_sub(debt_repaid)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let surplus_nad =
            market.normalize_amount(surplus_borrowed as u128, market.side(borrowed_asset).asset_decimals)?;
        let direction = match borrowed_asset {
            MarketAsset::Base => ConcentratedCurveDirection::BaseToQuote,
            MarketAsset::Quote => ConcentratedCurveDirection::QuoteToBase,
        };
        // A surplus worth less than one curve unit of the target sells for
        // nothing: the pool keeps it, as it keeps the floor of every quote,
        // and the exit goes through. Only a trade that pays nothing is refused.
        let mut target_nad = match geometry.quote_exact_in(start, surplus_nad, direction) {
            Ok(quote) => quote.amount_out,
            Err(error) if error == anchor_lang::error::Error::from(ErrorCode::InsufficientOutputAmount) => 0,
            Err(error) => return Err(error),
        };
        if let Some((low, high)) = bounds {
            // Selling the surplus: the bound that yields less target.
            let bounded = match borrowed_asset {
                MarketAsset::Base => Price::value_at(surplus_nad, low, Rounding::Down)?,
                MarketAsset::Quote => Price::amount_for(surplus_nad, high, Rounding::Down)?,
            };
            target_nad = target_nad.min(bounded);
        }
        let target_from_surplus =
            market.denormalize_amount_floor(target_nad, market.side(target_asset).asset_decimals)?;
        return target_redeemed
            .checked_add(target_from_surplus)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into());
    }

    let borrowed_shortfall = debt_repaid
        .checked_sub(borrowed_redeemed)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let shortfall_nad =
        market.normalize_amount(borrowed_shortfall as u128, market.side(borrowed_asset).asset_decimals)?;
    let direction = match target_asset {
        MarketAsset::Base => ConcentratedCurveDirection::BaseToQuote,
        MarketAsset::Quote => ConcentratedCurveDirection::QuoteToBase,
    };
    let quote = geometry.quote_exact_out(start, shortfall_nad, direction)?;
    let mut target_nad = quote.amount_in;
    if let Some((low, high)) = bounds {
        // Covering the shortfall: the bound that retains more target.
        let bounded = match target_asset {
            MarketAsset::Base => Price::amount_for(shortfall_nad, low, Rounding::Up)?,
            MarketAsset::Quote => Price::value_at(shortfall_nad, high, Rounding::Up)?,
        };
        target_nad = target_nad.max(bounded);
    }
    let target_retained = market.denormalize_amount_ceil(target_nad, market.side(target_asset).asset_decimals)?;
    require_gte!(target_redeemed, target_retained, ErrorCode::HlpSettlementUnavailable);
    target_redeemed
        .checked_sub(target_retained)
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HlpCurvePrices {
    base_in_quote_e18: u128,
}

impl HlpCurvePrices {
    pub(super) const fn base_in_quote_e18(self) -> u128 {
        self.base_in_quote_e18
    }

    /// The value of `amount` of one asset in the other's unit, or itself.
    pub(super) fn convert(self, amount: u128, from: MarketAsset, to: MarketAsset, rounding: Rounding) -> Result<u128> {
        match (from, to) {
            (MarketAsset::Base, MarketAsset::Quote) => Price::value_at(amount, self.base_in_quote_e18, rounding),
            (MarketAsset::Quote, MarketAsset::Base) => Price::amount_for(amount, self.base_in_quote_e18, rounding),
            _ => Ok(amount),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ProportionalRebalanceAmounts {
    target_leg_amount: u64,
    borrowed_leg_amount: u64,
    debt_amount: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HlpValuation {
    ideal_delta: i128,
    nav_nad: u128,
    values: HlpInventoryValuesNad,
    prices: HlpCurvePrices,
    proportional_hedge_available: bool,
}

fn current_hlp_valuation_with_prices(
    market: &Market,
    target_asset: MarketAsset,
    prices: HlpCurvePrices,
) -> Result<HlpValuation> {
    let values = current_hlp_inventory_values_nad_with_prices(market, target_asset, prices)?;
    hlp_valuation_from_values(values, prices)
}

fn hlp_valuation_from_values(values: HlpInventoryValuesNad, prices: HlpCurvePrices) -> Result<HlpValuation> {
    let collateral = values
        .target_inventory_value_nad
        .checked_add(values.opposite_inventory_value_nad)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let debt = values.debt_value_nad;
    let nav_nad = collateral.saturating_sub(debt);
    let ideal_delta = if values.target_inventory_value_nad == 0 {
        hlp_opposite_exposure_nad(values)?
    } else {
        let exposure = hlp_opposite_exposure_nad(values)?;
        if exposure == 0 {
            0
        } else {
            let opposite_magnitude = mul_div_u128(
                exposure.unsigned_abs(),
                values.opposite_inventory_value_nad,
                values.target_inventory_value_nad,
            )?;
            let total_magnitude = exposure
                .unsigned_abs()
                .checked_add(opposite_magnitude)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            if exposure < 0 {
                if total_magnitude == 1_u128 << 127 {
                    i128::MIN
                } else {
                    i128::try_from(total_magnitude)
                        .map_err(|_| ErrorCode::MarketMathOverflow)?
                        .checked_neg()
                        .ok_or(ErrorCode::MarketMathOverflow)?
                }
            } else {
                i128::try_from(total_magnitude).map_err(|_| ErrorCode::MarketMathOverflow)?
            }
        }
    };
    Ok(HlpValuation {
        ideal_delta,
        nav_nad,
        values,
        prices,
        proportional_hedge_available: values.target_inventory_value_nad > 0,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HlpEntryDisposition {
    Settled,
    ControllerGranularityLimited,
    Actionable,
    CashConstrained,
    Unhedgeable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HlpEntryState {
    pub(crate) disposition: HlpEntryDisposition,
    residual_exposure: i128,
    nav_nad: u128,
}

pub(crate) fn current_hlp_entry_state_with_prices(
    market: &Market,
    target_asset: MarketAsset,
    prices: HlpCurvePrices,
) -> Result<HlpEntryState> {
    let valuation = current_hlp_valuation_with_prices(market, target_asset, prices)?;
    let residual_exposure = recognized_hlp_residual_exposure(market, target_asset, valuation)?;
    let disposition = if residual_exposure == 0 {
        HlpEntryDisposition::Settled
    } else if !valuation.proportional_hedge_available || valuation.nav_nad == 0 {
        HlpEntryDisposition::Unhedgeable
    } else if residual_exposure > 0 {
        'entry: {
            let amounts = proportional_rebalance_amounts(market, target_asset, residual_exposure, valuation)?;
            if !complete_rebalance_amounts(amounts) {
                break 'entry HlpEntryDisposition::ControllerGranularityLimited;
            }
            let (base_leg, quote_leg) = match target_asset {
                MarketAsset::Base => (amounts.target_leg_amount, amounts.borrowed_leg_amount),
                MarketAsset::Quote => (amounts.borrowed_leg_amount, amounts.target_leg_amount),
            };
            let shares = market.srlp_for_deposit(
                market.curve_reserve(MarketAsset::Base)?,
                market.curve_reserve(MarketAsset::Quote)?,
                base_leg,
                quote_leg,
            )?;
            if shares == 0 {
                break 'entry HlpEntryDisposition::ControllerGranularityLimited;
            }
            if market.hlp_funding_headroom(target_asset.opposite())? < amounts.debt_amount {
                break 'entry HlpEntryDisposition::CashConstrained;
            }
            HlpEntryDisposition::Actionable
        }
    } else {
        'entry: {
            let (borrow_index, debt_shares, debt_principal, vault_srlp) = match target_asset {
                MarketAsset::Base => (
                    market.debt.quote_borrow_index_nad,
                    market.base_hlp_vault.debt_shares,
                    market.base_hlp_vault.debt_principal,
                    market.base_hlp_vault.srlp_shares,
                ),
                MarketAsset::Quote => (
                    market.debt.base_borrow_index_nad,
                    market.quote_hlp_vault.debt_shares,
                    market.quote_hlp_vault.debt_principal,
                    market.quote_hlp_vault.srlp_shares,
                ),
            };
            if debt_shares == 0 || vault_srlp == 0 || valuation.values.debt_value_nad == 0 {
                break 'entry HlpEntryDisposition::Unhedgeable;
            }
            let collateral_value_nad = valuation
                .values
                .target_inventory_value_nad
                .checked_add(valuation.values.opposite_inventory_value_nad)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            let requested_delta_nad = residual_exposure.unsigned_abs();
            if collateral_value_nad.min(valuation.values.debt_value_nad) < requested_delta_nad
                || requested_delta_nad == 0
            {
                break 'entry HlpEntryDisposition::Unhedgeable;
            }
            let feasible_delta = -i128::try_from(requested_delta_nad).map_err(|_| ErrorCode::MarketMathOverflow)?;
            let amounts = proportional_rebalance_amounts(market, target_asset, feasible_delta, valuation)?;
            if !complete_rebalance_amounts(amounts) {
                break 'entry HlpEntryDisposition::ControllerGranularityLimited;
            }
            let (base_leg, quote_leg) = match target_asset {
                MarketAsset::Base => (amounts.target_leg_amount, amounts.borrowed_leg_amount),
                MarketAsset::Quote => (amounts.borrowed_leg_amount, amounts.target_leg_amount),
            };
            let base_burn = srlp_shares_for_live_reserve_amount(market, MarketAsset::Base, base_leg)?;
            let quote_burn = srlp_shares_for_live_reserve_amount(market, MarketAsset::Quote, quote_leg)?;
            let srlp_burn = base_burn.min(quote_burn).min(vault_srlp);
            if srlp_burn == 0 {
                break 'entry HlpEntryDisposition::ControllerGranularityLimited;
            }
            let base_out = srlp_live_underlying_amount(market, MarketAsset::Base, srlp_burn)?;
            let quote_out = srlp_live_underlying_amount(market, MarketAsset::Quote, srlp_burn)?;
            if base_out == 0 || quote_out == 0 {
                break 'entry HlpEntryDisposition::ControllerGranularityLimited;
            }
            let (target_out, borrowed_out) = match target_asset {
                MarketAsset::Base => (base_out, quote_out),
                MarketAsset::Quote => (quote_out, base_out),
            };
            let borrowed_asset = target_asset.opposite();
            let removed_value_nad = asset_value_in_target_nad_with_prices(
                market,
                valuation.prices,
                target_asset,
                target_out,
                target_asset,
            )?
            .checked_add(asset_value_in_target_nad_with_prices(
                market,
                valuation.prices,
                borrowed_asset,
                borrowed_out,
                target_asset,
            )?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
            let current_debt_nadless = Debt::shares_to_debt(debt_shares, borrow_index)?;
            let current_debt = u64::try_from(current_debt_nadless).unwrap_or(u64::MAX);
            let repay = raw_amount_from_target_value_nad_with_prices(
                market,
                valuation.prices,
                borrowed_asset,
                target_asset,
                removed_value_nad,
            )?
            .min(current_debt);
            if repay == 0 {
                break 'entry HlpEntryDisposition::ControllerGranularityLimited;
            }
            let (_, interest_paid) =
                crate::math::realized_interest_split(repay, current_debt_nadless, u128::from(debt_principal))?;
            if market.side(borrowed_asset).reserves.cash_reserve < interest_paid {
                break 'entry HlpEntryDisposition::CashConstrained;
            }
            HlpEntryDisposition::Actionable
        }
    };
    Ok(HlpEntryState {
        disposition,
        residual_exposure,
        nav_nad: valuation.nav_nad,
    })
}

const fn complete_rebalance_amounts(amounts: ProportionalRebalanceAmounts) -> bool {
    amounts.target_leg_amount > 0 && amounts.borrowed_leg_amount > 0 && amounts.debt_amount > 0
}

/// Values both active hLP principals from a caller-proved executable price,
/// avoiding a duplicate curve solve when an identity-bound endpoint already
/// carries the marginal price.
pub(crate) fn current_hlp_signed_navs_with_prices(market: &Market, prices: HlpCurvePrices) -> Result<(i128, i128)> {
    let base = current_hlp_inventory_values_nad_with_prices(market, MarketAsset::Base, prices)?;
    let quote = current_hlp_inventory_values_nad_with_prices(market, MarketAsset::Quote, prices)?;
    let principal_nav = |values: HlpInventoryValuesNad| -> Result<i128> {
        let collateral = values
            .target_inventory_value_nad
            .checked_add(values.opposite_inventory_value_nad)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        signed_value_difference(collateral, values.debt_value_nad)
    };
    Ok((principal_nav(base)?, principal_nav(quote)?))
}

fn signed_value_difference(collateral_nad: u128, debt_nad: u128) -> Result<i128> {
    if collateral_nad >= debt_nad {
        i128::try_from(collateral_nad - debt_nad).map_err(|_| ErrorCode::MarketMathOverflow.into())
    } else {
        i128::try_from(debt_nad - collateral_nad)
            .map_err(|_| ErrorCode::MarketMathOverflow)?
            .checked_neg()
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }
}

pub(crate) fn rebase_hlp_tracking_for_socialized_loss(
    receipt: &mut HlpRebalanceReceipt,
    nav_before_nad: i128,
    nav_after_nad: i128,
) -> Result<()> {
    if receipt.tracking_loss_budget_nad == 0 {
        return Ok(());
    }
    let authorized_delta = nav_after_nad
        .checked_sub(nav_before_nad)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    receipt.tracking_start_nav_nad = receipt
        .tracking_start_nav_nad
        .checked_add(authorized_delta)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    Ok(())
}

pub(crate) fn checkpoint_one_hlp_with_prices(
    market: &mut Market,
    target_asset: MarketAsset,
    prices: HlpCurvePrices,
) -> Result<i128> {
    let valuation = current_hlp_valuation_with_prices(market, target_asset, prices)?;
    let nav = valuation.nav_nad;
    let ideal_delta = recognized_hlp_residual_exposure(market, target_asset, valuation)?;
    let vault = match target_asset {
        MarketAsset::Base => &mut market.base_hlp_vault,
        MarketAsset::Quote => &mut market.quote_hlp_vault,
    };
    vault.last_nav_nad = nav;
    vault.residual_exposure = ideal_delta;
    // This reference belongs to the last actual hLP settlement/rebalance.
    // Updating it during a generic market checkpoint would make the later
    // settlement-divergence guard compare the current price with itself.
    Ok(ideal_delta)
}

pub(crate) fn checkpoint_hlp_yield_from_srlp(market: &mut Market, target_asset: MarketAsset) -> Result<()> {
    let srlp_shares = match target_asset {
        MarketAsset::Base => market.base_hlp_vault.srlp_shares,
        MarketAsset::Quote => market.quote_hlp_vault.srlp_shares,
    };
    let slot = market.current_risk_slot();
    checkpoint_hlp_yield_from_srlp_shares(market, target_asset, srlp_shares, slot)
}

pub(crate) fn checkpoint_hlp_yield_from_srlp_shares(
    market: &mut Market,
    target_asset: MarketAsset,
    eligible_srlp_shares: u64,
    slot: u64,
) -> Result<()> {
    market.base_side.carry_forward_swap_fees()?;
    market.quote_side.carry_forward_swap_fees()?;
    let indexes = [
        market.base_side.fees.swap_fee_growth_index_q64,
        market.quote_side.fees.swap_fee_growth_index_q64,
    ];
    match target_asset {
        MarketAsset::Base => {
            market
                .base_hlp_vault
                .checkpoint_yield_from_srlp_shares(indexes, eligible_srlp_shares, slot)
        }
        MarketAsset::Quote => {
            market
                .quote_hlp_vault
                .checkpoint_yield_from_srlp_shares(indexes, eligible_srlp_shares, slot)
        }
    }
}

/// One executable forward price supplies both hLP valuation directions through
/// multiplication or division. Re-evaluating the curve for every inventory and
/// debt leg would exhaust Solana's non-freeing 32 KiB heap on composite swaps.
pub(crate) fn current_hlp_curve_prices(market: &Market) -> Result<HlpCurvePrices> {
    let price_e18 = market
        .current_concentrated_spot_price_e18()?
        .ok_or(ErrorCode::BrokenInvariant)?;
    hlp_curve_prices_from_base_price_e18(price_e18)
}

pub(crate) fn hlp_curve_prices_from_base_price_e18(base_in_quote_e18: u128) -> Result<HlpCurvePrices> {
    require!(base_in_quote_e18 > 0, ErrorCode::InvalidSettlementPrice);
    Ok(HlpCurvePrices { base_in_quote_e18 })
}

/// Economic value of an hLP share, including the srLP claim on public interest
/// already accrued into live reserves. The controller uses these same claims;
/// swap quotes independently exclude unpaid interest from trading reserves.
pub(super) fn hlp_share_nav_nad_with_prices(
    market: &Market,
    target_asset: MarketAsset,
    prices: HlpCurvePrices,
) -> Result<u128> {
    let vault = match target_asset {
        MarketAsset::Base => &market.base_hlp_vault,
        MarketAsset::Quote => &market.quote_hlp_vault,
    };
    if vault.hlp_supply == 0 {
        return Ok(0);
    }
    let base_claim = hlp_full_underlying_amount(market, target_asset, MarketAsset::Base)?;
    let quote_claim = hlp_full_underlying_amount(market, target_asset, MarketAsset::Quote)?;
    let base_value =
        asset_value_in_target_nad_with_prices(market, prices, MarketAsset::Base, base_claim, target_asset)?;
    let quote_value =
        asset_value_in_target_nad_with_prices(market, prices, MarketAsset::Quote, quote_claim, target_asset)?;
    let debt = current_hlp_inventory_values_nad_with_prices(market, target_asset, prices)?.debt_value_nad;
    base_value
        .checked_add(quote_value)
        .and_then(|assets| assets.checked_sub(debt))
        .ok_or_else(|| ErrorCode::Undercollateralized.into())
}

/// Parts of one market unit an entry reads the vault's value in. The atoms of a
/// mint with twelve or more decimals are the market's unit, so whole units
/// would round like whole atoms. Where the mints' decimals are further apart
/// than that, the largest amounts leave no room for parts, and a unit is worth
/// nothing.
fn hlp_exact_nav_precision(market: &Market) -> Result<u128> {
    let coarser = market.base_side.asset_decimals.min(market.quote_side.asset_decimals);
    let fits = market.amount_decimals()? - coarser <= MIN_AMOUNT_DECIMALS;
    Ok(if fits { 1 << 20 } else { 1 })
}

/// Both bounds use the same pre-entry mark and the indexed whole-atom debt.
/// Round claims and liabilities in opposite directions at each conversion.
#[inline(never)]
fn hlp_nav_bounds(market: &Market, target_asset: MarketAsset, prices: HlpCurvePrices) -> Result<(u128, u128)> {
    let vault = match target_asset {
        MarketAsset::Base => &market.base_hlp_vault,
        MarketAsset::Quote => &market.quote_hlp_vault,
    };
    if vault.hlp_supply == 0 {
        return Ok((0, 0));
    }
    let precision = hlp_exact_nav_precision(market)?;
    let precise = |value_nad: u128| -> Result<u128> {
        value_nad
            .checked_mul(precision)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    };
    let claim = |asset: MarketAsset| -> Result<(u128, u128)> {
        if vault.srlp_shares == 0 {
            return Ok((0, 0));
        }
        let side = market.side(asset);
        let reserve = market.normalize_amount(u128::from(market.curve_reserve(asset)?), side.asset_decimals)?;
        let (lo, rem) = mul_div_rem_u128(
            precise(reserve)?,
            u128::from(vault.srlp_shares),
            u128::from(side.shares.srlp_supply),
        )?;
        let hi = lo
            .checked_add(u128::from(rem != 0))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok((
            prices.convert(lo, asset, target_asset, Rounding::Down)?,
            prices.convert(hi, asset, target_asset, Rounding::Up)?,
        ))
    };
    let borrowed = target_asset.opposite();
    let debt = precise(market.normalize_amount(
        Debt::shares_to_debt(vault.debt_shares, market.debt.borrow_index(borrowed))?,
        market.side(borrowed).asset_decimals,
    )?)?;
    let own = claim(target_asset)?;
    let other = claim(borrowed)?;
    let net = |x: u128, y: u128, rounding| -> Result<u128> {
        let owed = prices.convert(debt, borrowed, target_asset, rounding)?;
        x.checked_add(y)
            .ok_or(ErrorCode::MarketMathOverflow)?
            .checked_sub(owed)
            .ok_or_else(|| ErrorCode::Undercollateralized.into())
    };
    Ok((net(own.0, other.0, Rounding::Up)?, net(own.1, other.1, Rounding::Down)?))
}

/// Price an additional mint at the frozen mark. Principal uses all P receipts.
/// Waiting fees and the live leftover use only H live receipts. The mint
/// satisfies separate limits for the incumbent cohort and the entrant.
/// See Dusk.Accounting.EntryCheck for both inequalities.
#[inline(never)]
fn hlp_repeat_mint(
    market: &Market,
    target: MarketAsset,
    prices: HlpCurvePrices,
    before: u128,
    after: (u128, u128),
    leftover: u128,
    backing_nad: u128,
) -> Result<u64> {
    let vault = match target {
        MarketAsset::Base => &market.base_hlp_vault,
        MarketAsset::Quote => &market.quote_hlp_vault,
    };
    let principal = u128::from(vault.principal_supply()?);
    let live = u128::from(vault.hlp_supply);
    require!(before > 0 && live > 0 && live <= principal, ErrorCode::BrokenInvariant);
    let precision = hlp_exact_nav_precision(market)?;
    let fee = |asset, raw: u64| -> Result<u128> {
        let amount = market
            .normalize_amount(u128::from(raw), market.side(asset).asset_decimals)?
            .checked_mul(precision)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        prices.convert(amount, asset, target, Rounding::Up)
    };
    let waiting = fee(MarketAsset::Base, vault.unallocated_base_swap_fee_amount)?
        .checked_add(fee(MarketAsset::Quote, vault.unallocated_quote_swap_fee_amount)?)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let lower = after.0.checked_add(leftover).ok_or(ErrorCode::MarketMathOverflow)?;
    let paid = backing_nad
        .checked_mul(precision)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let growth = lower.checked_sub(before).ok_or(ErrorCode::AmountZero)?;
    let credit = growth.min(paid);
    require!(credit > 0, ErrorCode::AmountZero);
    let pooled = waiting.checked_add(leftover).ok_or(ErrorCode::MarketMathOverflow)?;
    let cost = after
        .1
        .checked_add(pooled)
        .and_then(|v| v.checked_sub(credit))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let burned = principal - live;
    if burned == 0 || pooled == 0 {
        return u64::try_from(mul_div_u128(credit, principal, cost)?).map_err(|_| ErrorCode::MarketMathOverflow.into());
    }

    // Growth is divided among live receipts. A single P/H estimate can
    // needlessly withhold a receipt. Tighten the bound at most twice,
    // keeping the largest independently safe whole mint. The bound at
    // every r is valid, even if the iterations do not converge.
    let incumbent = before
        .checked_add(mul_div_ceil_u128(waiting, principal, live)?)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let mut r = 0;
    for _ in 0..3 {
        let total = live.checked_add(r).ok_or(ErrorCode::SupplyOverflow)?;
        // For n new receipts, n/(H+n) <= (r^2 + H*n)/(H+r)^2.
        // X covers the constant part of the live payout, C the slope
        // multiplied by (P-H)*(H+r)/H. Round both against the entrant.
        let project = |v| mul_div_ceil_u128(v, r, total);
        let x = project(project(pooled)?)?;
        let c = mul_div_ceil_u128(pooled, burned, total)?;
        let old_credit = if leftover >= x {
            growth
                .checked_add(mul_div_u128(leftover - x, burned, live)?)
                .ok_or(ErrorCode::MarketMathOverflow)?
        } else {
            growth.saturating_sub(mul_div_ceil_u128(x - leftover, burned, live)?)
        };
        let new_credit = credit.saturating_sub(mul_div_ceil_u128(x, burned, principal)?);
        let limit = |value: u128, base: u128, count: u128| {
            let price = base
                .checked_add(mul_div_ceil_u128(c, count, total)?)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            mul_div_u128(value, principal, price)
        };
        let n = limit(old_credit, incumbent, principal)?.min(limit(new_credit, cost, live)?);
        if n <= r {
            break;
        }
        r = n;
    }
    u64::try_from(r).map_err(|_| ErrorCode::MarketMathOverflow.into())
}

fn hlp_nav_nad_with_prices(market: &Market, target_asset: MarketAsset, prices: HlpCurvePrices) -> Result<u128> {
    let values = current_hlp_inventory_values_nad_with_prices(market, target_asset, prices)?;
    let collateral = values
        .target_inventory_value_nad
        .checked_add(values.opposite_inventory_value_nad)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let debt = values.debt_value_nad;
    collateral
        .checked_sub(debt)
        .ok_or_else(|| ErrorCode::Undercollateralized.into())
}

pub(super) fn srlp_live_underlying_amount(market: &Market, asset: MarketAsset, srlp_amount: u64) -> Result<u64> {
    let side = market.side(asset);
    srlp_live_underlying_amount_from_values(side.reserves.live_reserve, side.shares.srlp_supply, srlp_amount)
}

fn hlp_underlying_for_srlp(market: &Market, asset: MarketAsset, srlp_amount: u64) -> Result<u64> {
    srlp_live_underlying_amount_from_values(
        u128::from(market.curve_reserve(asset)?),
        market.side(asset).shares.srlp_supply,
        srlp_amount,
    )
}

/// Debt above each active vault’s claim, in borrowed-token atoms.
pub(crate) fn hlp_recovery_gaps(market: &Market) -> Result<[u64; 2]> {
    let mut gaps = [0; 2];
    for (index, target) in [MarketAsset::Base, MarketAsset::Quote].into_iter().enumerate() {
        let vault = match target {
            MarketAsset::Base => market.base_hlp_vault,
            MarketAsset::Quote => market.quote_hlp_vault,
        };
        if vault.srlp_shares == 0 || vault.debt_shares == 0 || market.hlp_frozen(target) {
            continue;
        }
        let borrowed = target.opposite();
        let claim = hlp_full_underlying_amount(market, target, borrowed)?;
        let debt = u64::try_from(Debt::shares_to_debt(
            vault.debt_shares,
            market.debt.borrow_index(borrowed),
        )?)
        .map_err(|_| ErrorCode::DebtMathOverflow)?;
        gaps[index] = debt.saturating_sub(claim);
    }
    Ok(gaps)
}

pub(super) fn hlp_full_underlying_amount(market: &Market, target: MarketAsset, asset: MarketAsset) -> Result<u64> {
    let vault = if target == MarketAsset::Base {
        &market.base_hlp_vault
    } else {
        &market.quote_hlp_vault
    };
    hlp_underlying_for_srlp(market, asset, vault.srlp_shares)
}

fn srlp_live_underlying_amount_from_values(live_reserve: u128, supply: u64, srlp_amount: u64) -> Result<u64> {
    if srlp_amount == 0 {
        return Ok(0);
    }
    require_gte!(supply, srlp_amount, ErrorCode::InsufficientBalance);
    let amount = mul_div_u128(srlp_amount as u128, live_reserve, supply as u128)?;
    u64::try_from(amount).map_err(|_| ErrorCode::MarketMathOverflow.into())
}

pub(super) fn asset_value_in_target_nad_with_prices(
    market: &Market,
    prices: HlpCurvePrices,
    asset: MarketAsset,
    amount: u64,
    target_asset: MarketAsset,
) -> Result<u128> {
    if amount == 0 {
        return Ok(0);
    }
    let amount_nad = market.normalize_amount(amount as u128, market.side(asset).asset_decimals)?;
    prices.convert(amount_nad, asset, target_asset, Rounding::Down)
}

fn current_hlp_inventory_values_nad_with_prices(
    market: &Market,
    target_asset: MarketAsset,
    prices: HlpCurvePrices,
) -> Result<HlpInventoryValuesNad> {
    let opposite_asset = target_asset.opposite();
    let target_underlying = hlp_full_underlying_amount(market, target_asset, target_asset)?;
    let opposite_underlying = hlp_full_underlying_amount(market, target_asset, opposite_asset)?;
    let debt_amount = u64::try_from(match target_asset {
        MarketAsset::Base => {
            Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad)?
        }
        MarketAsset::Quote => {
            Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad)?
        }
    })
    .map_err(|_| ErrorCode::DebtMathOverflow)?;
    Ok(HlpInventoryValuesNad {
        target_inventory_value_nad: asset_value_in_target_nad_with_prices(
            market,
            prices,
            target_asset,
            target_underlying,
            target_asset,
        )?,
        opposite_inventory_value_nad: asset_value_in_target_nad_with_prices(
            market,
            prices,
            opposite_asset,
            opposite_underlying,
            target_asset,
        )?,
        debt_value_nad: asset_value_in_target_nad_with_prices(
            market,
            prices,
            opposite_asset,
            debt_amount,
            target_asset,
        )?,
    })
}

pub(crate) fn consume_hlp_tracking_unrealized_interest(
    receipt: &mut HlpRebalanceReceipt,
    asset: MarketAsset,
    amount: u64,
) -> Result<()> {
    if receipt.tracking_loss_budget_nad == 0 {
        return Ok(());
    }
    let tracked = match asset {
        MarketAsset::Base => &mut receipt.tracking_base_unrealized_interest,
        MarketAsset::Quote => &mut receipt.tracking_quote_unrealized_interest,
    };
    require_gte!(*tracked, amount, ErrorCode::BrokenInvariant);
    *tracked = tracked.checked_sub(amount).ok_or(ErrorCode::MarketMathOverflow)?;
    Ok(())
}

fn raw_amount_from_target_value_nad_with_prices(
    market: &Market,
    prices: HlpCurvePrices,
    asset: MarketAsset,
    target_asset: MarketAsset,
    value_nad: u128,
) -> Result<u64> {
    if value_nad == 0 {
        return Ok(0);
    }
    let amount_nad = if asset == target_asset {
        value_nad
    } else {
        match asset {
            MarketAsset::Base => Price::amount_for(value_nad, prices.base_in_quote_e18(), Rounding::Down)?,
            MarketAsset::Quote => Price::value_at(value_nad, prices.base_in_quote_e18(), Rounding::Down)?,
        }
    };
    market.denormalize_amount_floor(amount_nad, market.side(asset).asset_decimals)
}

fn proportional_rebalance_amounts(
    market: &Market,
    target_asset: MarketAsset,
    total_value_delta_nad: i128,
    valuation: HlpValuation,
) -> Result<ProportionalRebalanceAmounts> {
    if total_value_delta_nad == 0 {
        return Ok(ProportionalRebalanceAmounts::default());
    }
    let collateral_value = valuation
        .values
        .target_inventory_value_nad
        .checked_add(valuation.values.opposite_inventory_value_nad)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    require!(collateral_value > 0, ErrorCode::DenominatorOverflow);
    let total_value_delta = total_value_delta_nad.unsigned_abs();
    let target_value_delta = mul_div_u128(
        total_value_delta,
        valuation.values.target_inventory_value_nad,
        collateral_value,
    )?;
    let borrowed_value_delta = total_value_delta
        .checked_sub(target_value_delta)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let target_leg_amount = raw_amount_from_target_value_nad_with_prices(
        market,
        valuation.prices,
        target_asset,
        target_asset,
        target_value_delta,
    )?;
    let borrowed_asset = target_asset.opposite();
    let borrowed_leg_amount = raw_amount_from_target_value_nad_with_prices(
        market,
        valuation.prices,
        borrowed_asset,
        target_asset,
        borrowed_value_delta,
    )?;
    let debt_amount = raw_amount_from_target_value_nad_with_prices(
        market,
        valuation.prices,
        borrowed_asset,
        target_asset,
        total_value_delta,
    )?;
    Ok(ProportionalRebalanceAmounts {
        target_leg_amount,
        borrowed_leg_amount,
        debt_amount,
    })
}

fn srlp_shares_for_live_reserve_amount(market: &Market, asset: MarketAsset, reserve_amount: u64) -> Result<u64> {
    if reserve_amount == 0 {
        return Ok(0);
    }
    let side = market.side(asset);
    require!(
        side.reserves.live_reserve > 0 && side.shares.srlp_supply > 0,
        ErrorCode::InsufficientLiquidity
    );
    side.shares
        .shares_for_deposit(side.reserves.live_reserve, reserve_amount)
}

fn proportional(amount: u64, numerator: u64, denominator: u64) -> Result<u64> {
    let value = (amount as u128)
        .checked_mul(numerator as u128)
        .and_then(|value| value.checked_div(denominator as u128))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    u64::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow.into())
}

/// Debt shares an hLP exit burns. The exiting holder takes floored asset
/// claims, so it also takes at least its fraction of the vault's indexed
/// debt, rounded up and capped at the floored total. From the floored
/// proportional share count, this burns the fewest shares whose aggregate
/// debt reduction reaches that amount. A plain floor could leave up to an
/// atom of the borrowed asset's debt with the remaining holders, and burned
/// no shares for an exit below one share.
fn hlp_exit_debt_shares(debt_shares: u128, hlp_amount: u64, hlp_supply: u64, borrow_index_nad: u128) -> Result<u128> {
    let floored = debt_shares
        .checked_mul(hlp_amount as u128)
        .and_then(|value| value.checked_div(hlp_supply as u128))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    if debt_shares == 0 {
        return Ok(floored);
    }
    require!(borrow_index_nad >= NAD as u128, ErrorCode::DebtShareDivisionOverflow);
    let debt = Debt::shares_to_debt(debt_shares, borrow_index_nad)?;
    let indexed = debt_shares
        .checked_mul(borrow_index_nad)
        .ok_or(ErrorCode::DebtShareMathOverflow)?;
    let owed = mul_div_ceil_u128(indexed, hlp_amount as u128, hlp_supply as u128 * NAD as u128)?.min(debt);
    // Remaining shares r leave floor(r * index / NAD) <= debt - owed exactly
    // when r * index < (debt - owed + 1) * NAD.
    let limit = debt
        .checked_sub(owed)
        .and_then(|left| left.checked_add(1))
        .and_then(|left| left.checked_mul(NAD as u128))
        .ok_or(ErrorCode::DebtShareMathOverflow)?;
    let max_remaining = (limit - 1) / borrow_index_nad;
    Ok(floored.max(debt_shares.saturating_sub(max_remaining)))
}

/// Borrowed-asset debt an hLP exit repays. A vault whose borrowed claim
/// rounds below one atom owns srLP with no debt: a dust first cohort, or the
/// holders left after a partial exit took the last debt atom. Its exits burn
/// no debt shares and repay nothing. Rejecting that zero burn would leave the
/// vault with no exit and no orphan close.
fn hlp_exit_debt_repaid(vault_debt_shares: u128, shares_burned: u128, borrow_index_nad: u128) -> Result<u64> {
    if vault_debt_shares == 0 {
        return Ok(0);
    }
    Debt::aggregate_debt_reduction_for_shares(vault_debt_shares, shares_burned, borrow_index_nad)
}

#[cfg(test)]
include!("../../../tests/support/hlp_engine.rs");

#[path = "installed_hedge.rs"]
mod installed_hedge;
