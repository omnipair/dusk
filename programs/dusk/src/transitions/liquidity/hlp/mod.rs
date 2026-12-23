mod engine;
mod flash;
mod flash_terminal;
pub use flash::HlpFlashQuote;
pub(crate) use flash_terminal::HlpFlashTerminalSettlement;
mod harvest;
pub(crate) mod integrated;
pub(crate) mod recovery;
mod rounding;
pub(crate) mod solver;

pub use engine::*;
pub(crate) use integrated::*;
pub(crate) use recovery::*;
pub use rounding::{HlpFlashSettlement, SettlementRounding};
pub(crate) use solver::*;

use super::*;
use crate::transitions::{
    amm::{ConcentratedCurveDirection, ConcentratedIntegratedAmmQuote, SpotPrices},
    DebtClearance, DebtRepaymentQuote, HlpRecoveryBreakdown,
};
use crate::{constants::*, math::*, state::*};

/// Post-transition exposure is protocol dust only when it is no more than
/// 0.00001 target tokens and no more than one part per million of current hLP
/// NAV. Beyond that only the rounding of a whole-atom settlement is accepted
/// (`hlp_settlement_rounding_nad`), so coarse assets and small vaults never
/// hide a larger constrained gap.
const HLP_REBALANCE_DUST_MAX_NAD: u128 = 10_000;
const HLP_REBALANCE_DUST_NAV_DENOMINATOR: u128 = 1_000_000;

impl HlpVault {
    pub fn initialize(&mut self, srlp_vault: Pubkey) {
        self.srlp_vault = srlp_vault;
    }

    pub(crate) fn principal_supply(&self) -> Result<u64> {
        self.hlp_supply
            .checked_add(self.forfeited_hlp_supply)
            .ok_or_else(|| error!(ErrorCode::SupplyOverflow))
    }

    pub fn mint_hlp(&mut self, amount: u64) -> Result<()> {
        require!(amount > 0, ErrorCode::AmountZero);
        self.principal_supply()?
            .checked_add(amount)
            .ok_or(ErrorCode::SupplyOverflow)?;
        self.hlp_supply += amount;
        // New receipts start a live cohort; it is no longer terminal.
        self.terminal_settled = false;
        Ok(())
    }

    pub fn burn_hlp(&mut self, amount: u64) -> Result<()> {
        require!(amount > 0, ErrorCode::AmountZero);
        self.hlp_supply = self.hlp_supply.checked_sub(amount).ok_or(ErrorCode::SupplyUnderflow)?;
        if self.hlp_supply == 0 {
            require_eq!(self.srlp_shares, 0, ErrorCode::BrokenInvariant);
            require_eq!(self.base_hlp_live_reserve, 0, ErrorCode::BrokenInvariant);
            require_eq!(self.quote_hlp_live_reserve, 0, ErrorCode::BrokenInvariant);
            require_eq!(self.debt_shares, 0, ErrorCode::BrokenInvariant);
            require_eq!(self.debt_principal, 0, ErrorCode::BrokenInvariant);
            // A fully closed vault has no economic exposure. Do not leave a
            // stale fail-closed signal that would keep the next generation of
            // deposits gated after every share and debt claim is gone.
            self.forfeited_hlp_supply = 0;
            self.residual_exposure = 0;
            self.funding_apr_ema_nad = 0;
            self.funding_apr_ema_last_slot = 0;
        }
        Ok(())
    }

    /// The vault holds no position: no srLP, funding debt, live reserve,
    /// residual exposure or open flash debit. Receipts can still be
    /// outstanding: swaps round a dust cohort down to nothing without
    /// burning them, and its cached NAV keeps the value it had before.
    pub(crate) fn holds_nothing(&self) -> bool {
        self.srlp_shares == 0
            && self.debt_shares == 0
            && self.debt_principal == 0
            && self.base_hlp_live_reserve == 0
            && self.quote_hlp_live_reserve == 0
            && self.residual_exposure == 0
            && self.flash_collateral_debit == 0
    }

    pub fn debit_srlp(&mut self, shares: u64) -> Result<()> {
        self.srlp_shares = self.srlp_shares.checked_sub(shares).ok_or(ErrorCode::SupplyUnderflow)?;
        Ok(())
    }

    pub fn hlp_live_reserve(&self, asset: MarketAsset) -> u64 {
        match asset {
            MarketAsset::Base => self.base_hlp_live_reserve,
            MarketAsset::Quote => self.quote_hlp_live_reserve,
        }
    }

    pub fn debit_hlp_live_reserve(&mut self, asset: MarketAsset, amount: u64) -> Result<()> {
        let reserve = match asset {
            MarketAsset::Base => &mut self.base_hlp_live_reserve,
            MarketAsset::Quote => &mut self.quote_hlp_live_reserve,
        };
        *reserve = reserve.checked_sub(amount).ok_or(ErrorCode::ReserveUnderflow)?;
        Ok(())
    }

    pub fn clear_debt_repay(&mut self, shares_burned: u128, borrow_index_nad: u128) -> Result<DebtClearance> {
        if self.debt_shares == 0 && shares_burned == 0 {
            // A vault with no debt exits without repaying anything.
            return Ok(DebtClearance::default());
        }
        require!(shares_burned > 0, ErrorCode::DebtShareDivisionOverflow);
        require_gte!(self.debt_shares, shares_burned, ErrorCode::DebtShareMathOverflow);
        let total_debt = Debt::shares_to_debt(self.debt_shares, borrow_index_nad)?;
        let remaining_shares = self
            .debt_shares
            .checked_sub(shares_burned)
            .ok_or(ErrorCode::DebtShareMathOverflow)?;
        let remaining_debt = Debt::shares_to_debt(remaining_shares, borrow_index_nad)?;
        let debt_reduced_u128 = total_debt
            .checked_sub(remaining_debt)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let debt_reduced = u64::try_from(debt_reduced_u128).map_err(|_| ErrorCode::DebtMathOverflow)?;

        let principal = u128::from(self.debt_principal).min(total_debt);
        let (principal_paid, interest_paid) =
            crate::math::realized_interest_split(debt_reduced, total_debt, principal)?;
        let remaining_debt = u64::try_from(remaining_debt).map_err(|_| ErrorCode::DebtMathOverflow)?;
        self.debt_shares = remaining_shares;
        self.debt_principal = self.debt_principal.saturating_sub(principal_paid);
        if self.debt_shares == 0 {
            self.debt_principal = 0;
        }

        Ok(DebtClearance {
            shares_burned,
            cash_repaid: debt_reduced,
            debt_reduced,
            aggregate_debt_reduced: debt_reduced,
            principal_paid,
            interest_paid,
            remaining_debt,
            position_principal_reduced: principal_paid,
        })
    }

    pub fn repayment_for_max(&self, max_repay_amount: u64, borrow_index_nad: u128) -> Result<DebtRepaymentQuote> {
        Debt::repayment_for_max(self.debt_shares, self.debt_shares, borrow_index_nad, max_repay_amount)
    }

    /// Pass the srLP swap-fee growth of vault-held shares through to hLP
    /// holders. Interest reaches hLP holders directly at accrual.
    ///
    /// Fees the vault earns in a slot reach holders at its first checkpoint
    /// in a later slot, over the receipts held then. Every receipt mint or
    /// burn checkpoints first, so receipts minted and burned within one slot
    /// share none of the fees earned in it.
    pub fn checkpoint_yield_from_srlp_shares(
        &mut self,
        swap_fee_growth_indexes_q64: [u128; 2],
        eligible_srlp_shares: u64,
        slot: u64,
    ) -> Result<()> {
        let (base_swap_fee_amount, base_swap_fee_remainder_q64) = accrue_fee_liability_with_remainder(
            eligible_srlp_shares,
            swap_fee_growth_indexes_q64[0],
            self.base_swap_fee_checkpoint_q64,
            self.base_swap_fee_remainder_q64,
        )?;
        let (quote_swap_fee_amount, quote_swap_fee_remainder_q64) = accrue_fee_liability_with_remainder(
            eligible_srlp_shares,
            swap_fee_growth_indexes_q64[1],
            self.quote_swap_fee_checkpoint_q64,
            self.quote_swap_fee_remainder_q64,
        )?;
        // Within a slot, new fees only wait. The first checkpoint of a new
        // slot publishes everything waiting, before any receipt changes.
        let new_slot = slot != self.fee_slot;
        let publish_supply = if new_slot { self.hlp_supply } else { 0 };
        credit_hlp_growth(
            publish_supply,
            &mut self.unallocated_base_swap_fee_amount,
            &mut self.base_swap_fee_growth_index_q64,
            &mut self.base_swap_fee_growth_remainder_scaled,
            base_swap_fee_amount,
        )?;
        credit_hlp_growth(
            publish_supply,
            &mut self.unallocated_quote_swap_fee_amount,
            &mut self.quote_swap_fee_growth_index_q64,
            &mut self.quote_swap_fee_growth_remainder_scaled,
            quote_swap_fee_amount,
        )?;
        self.fee_slot_supply = if new_slot {
            self.hlp_supply
        } else {
            self.fee_slot_supply.min(self.hlp_supply)
        };
        self.fee_slot = slot;
        self.base_swap_fee_checkpoint_q64 = swap_fee_growth_indexes_q64[0];
        self.quote_swap_fee_checkpoint_q64 = swap_fee_growth_indexes_q64[1];
        self.base_swap_fee_remainder_q64 = base_swap_fee_remainder_q64;
        self.quote_swap_fee_remainder_q64 = quote_swap_fee_remainder_q64;
        Ok(())
    }

    /// Vault srLP that earns swap fees in `slot`: only as much as backs the
    /// lowest receipt supply its checkpoints saw in the slot. The rest of
    /// its share goes to ordinary srLP.
    pub(crate) fn fee_srlp_shares(&self, slot: u64) -> Result<u64> {
        if slot != self.fee_slot || self.hlp_supply <= self.fee_slot_supply {
            return Ok(self.srlp_shares);
        }
        u64::try_from(mul_div_u128(
            u128::from(self.srlp_shares),
            u128::from(self.fee_slot_supply),
            u128::from(self.hlp_supply),
        )?)
        .map_err(|_| ErrorCode::SupplyOverflow.into())
    }

    pub fn yield_growth_indexes(&self, revenue_asset: MarketAsset) -> (u128, u128) {
        match revenue_asset {
            MarketAsset::Base => (self.base_swap_fee_growth_index_q64, self.base_interest_growth_index_q64),
            MarketAsset::Quote => (
                self.quote_swap_fee_growth_index_q64,
                self.quote_interest_growth_index_q64,
            ),
        }
    }
}

/// Publishes one hLP vault's srLP-owned revenue through the same exact Q64
/// distributor used by the outer srLP tier, retaining whole atoms only while
/// the hLP supply is zero.
fn credit_hlp_growth(
    hlp_supply: u64,
    unallocated_amount: &mut u64,
    growth_index_q64: &mut u128,
    growth_remainder_scaled: &mut u64,
    new_amount: u64,
) -> Result<()> {
    *unallocated_amount = unallocated_amount
        .checked_add(new_amount)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    if hlp_supply == 0 || (*unallocated_amount == 0 && *growth_remainder_scaled == 0) {
        return Ok(());
    }
    let allocated = *unallocated_amount;
    let (growth_delta, remainder_scaled) = distribute_growth_q64(allocated, hlp_supply, *growth_remainder_scaled)?;
    *growth_index_q64 = growth_index_q64
        .checked_add(growth_delta)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    *unallocated_amount = unallocated_amount
        .checked_sub(allocated)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    *growth_remainder_scaled = remainder_scaled;
    Ok(())
}

/// The last receipt of either a live or retired hLP cohort receives any
/// sub-atom carry that could not be distributed through its growth indexes.
pub(crate) fn drain_hlp_vault_unallocated_yield(
    vault: &mut HlpVault,
    base_yield_account: &mut YieldAccount,
    quote_yield_account: &mut YieldAccount,
) -> Result<()> {
    require_eq!(vault.hlp_supply, 0, ErrorCode::BrokenInvariant);
    base_yield_account.credit_unallocated(
        vault.unallocated_base_swap_fee_amount,
        vault.unallocated_base_interest_amount,
        (vault.base_swap_fee_remainder_q64 as u128)
            .checked_add(vault.base_swap_fee_growth_remainder_scaled as u128)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        vault.base_interest_growth_remainder_scaled as u128,
    )?;
    quote_yield_account.credit_unallocated(
        vault.unallocated_quote_swap_fee_amount,
        vault.unallocated_quote_interest_amount,
        (vault.quote_swap_fee_remainder_q64 as u128)
            .checked_add(vault.quote_swap_fee_growth_remainder_scaled as u128)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        vault.quote_interest_growth_remainder_scaled as u128,
    )?;
    vault.unallocated_base_swap_fee_amount = 0;
    vault.unallocated_base_interest_amount = 0;
    vault.unallocated_quote_swap_fee_amount = 0;
    vault.unallocated_quote_interest_amount = 0;
    vault.base_swap_fee_remainder_q64 = 0;
    vault.quote_swap_fee_remainder_q64 = 0;
    vault.base_swap_fee_growth_remainder_scaled = 0;
    vault.base_interest_growth_remainder_scaled = 0;
    vault.quote_swap_fee_growth_remainder_scaled = 0;
    vault.quote_interest_growth_remainder_scaled = 0;
    Ok(())
}

impl Market {
    pub fn has_active_hlp(&self) -> bool {
        self.base_hlp_vault.hlp_supply > 0
            || self.base_hlp_vault.residual_exposure != 0
            || self.quote_hlp_vault.hlp_supply > 0
            || self.quote_hlp_vault.residual_exposure != 0
    }

    pub fn hlp_yield_growth_indexes(&self, hlp_asset: MarketAsset, revenue_asset: MarketAsset) -> (u128, u128) {
        match hlp_asset {
            MarketAsset::Base => self.base_hlp_vault.yield_growth_indexes(revenue_asset),
            MarketAsset::Quote => self.quote_hlp_vault.yield_growth_indexes(revenue_asset),
        }
    }

    /// Retire the target side's hLP cohort for a fresh receipt mint and
    /// return the retired vault for its cohort record. `recorded_supply` is
    /// the vault's hLP supply before a direct burn was reconciled.
    ///
    /// Only a cohort with receipts on record retires: live ones, or a
    /// terminally closed vault whose holders burned theirs directly. A side
    /// that never minted, or whose last holder exited, already takes a fresh
    /// first deposit on its current mint; rotating it would only hand the
    /// side's receipt mint to whoever calls.
    pub fn retire_hlp_cohort(
        &mut self,
        target_asset: MarketAsset,
        recorded_supply: u64,
        srlp_vault: Pubkey,
    ) -> Result<HlpVault> {
        require!(recorded_supply > 0, ErrorCode::InvalidHlpMintSupply);
        require!(
            self.hlp_terminally_closed(target_asset),
            ErrorCode::HlpSettlementUnavailable
        );
        let vault = match target_asset {
            MarketAsset::Base => &mut self.base_hlp_vault,
            MarketAsset::Quote => &mut self.quote_hlp_vault,
        };
        // Only an explicit terminal settlement retires a cohort; a vault a
        // swap rounded to zero keeps it until its holders exit.
        require!(vault.terminal_settled, ErrorCode::HlpSettlementUnavailable);
        require!(vault.flash_collateral_debit == 0, ErrorCode::LiquidationSessionActive);
        // Swap fees still waiting for a later slot go to this cohort's
        // holders before it retires.
        credit_hlp_growth(
            vault.hlp_supply,
            &mut vault.unallocated_base_swap_fee_amount,
            &mut vault.base_swap_fee_growth_index_q64,
            &mut vault.base_swap_fee_growth_remainder_scaled,
            0,
        )?;
        credit_hlp_growth(
            vault.hlp_supply,
            &mut vault.unallocated_quote_swap_fee_amount,
            &mut vault.quote_swap_fee_growth_index_q64,
            &mut vault.quote_swap_fee_growth_remainder_scaled,
            0,
        )?;
        Ok(core::mem::replace(
            vault,
            HlpVault {
                srlp_vault,
                ..HlpVault::default()
            },
        ))
    }

    pub fn drain_hlp_unallocated_yield(
        &mut self,
        hlp_asset: MarketAsset,
        base_yield_account: &mut YieldAccount,
        quote_yield_account: &mut YieldAccount,
    ) -> Result<()> {
        let vault = match hlp_asset {
            MarketAsset::Base => &mut self.base_hlp_vault,
            MarketAsset::Quote => &mut self.quote_hlp_vault,
        };
        drain_hlp_vault_unallocated_yield(vault, base_yield_account, quote_yield_account)
    }

    pub fn checkpoint_hlp_vaults(&mut self) -> Result<(i128, i128)> {
        let (base_delta, quote_delta, _) = self.checkpoint_hlp_vaults_with_price()?;
        Ok((base_delta, quote_delta))
    }

    pub(crate) fn checkpoint_hlp_vaults_with_price(&mut self) -> Result<(i128, i128, SpotPrices)> {
        let spot = self
            .current_concentrated_spot_prices_e18()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        let prices = hlp_curve_prices_from_base_price_e18(spot.base_e18)?;
        checkpoint_hlp_yield_from_srlp(self, MarketAsset::Base)?;
        checkpoint_hlp_yield_from_srlp(self, MarketAsset::Quote)?;
        let base_active = self.base_hlp_vault.hlp_supply > 0 || self.base_hlp_vault.residual_exposure != 0;
        let quote_active = self.quote_hlp_vault.hlp_supply > 0 || self.quote_hlp_vault.residual_exposure != 0;
        let base_delta = if base_active && !self.hlp_frozen(MarketAsset::Base) {
            checkpoint_one_hlp_with_prices(self, MarketAsset::Base, prices)?
        } else {
            0
        };
        let quote_delta = if quote_active && !self.hlp_frozen(MarketAsset::Quote) {
            checkpoint_one_hlp_with_prices(self, MarketAsset::Quote, prices)?
        } else {
            0
        };
        Ok((base_delta, quote_delta, spot))
    }

    pub fn checkpoint_hlp_yield_from_srlp(&mut self, target_asset: MarketAsset) -> Result<()> {
        checkpoint_hlp_yield_from_srlp(self, target_asset)
    }

    pub fn checkpoint_hlp_yield_from_srlp_shares(
        &mut self,
        target_asset: MarketAsset,
        eligible_srlp_shares: u64,
        slot: u64,
    ) -> Result<()> {
        checkpoint_hlp_yield_from_srlp_shares(self, target_asset, eligible_srlp_shares, slot)
    }

    /// srLP ownership that earns a swap fee in `slot`, and the vault srLP it
    /// leaves out. Ordinary srLP takes the left-out share, so receipts minted
    /// within the slot dilute neither ordinary LPs nor earlier hLP holders.
    pub(crate) fn swap_fee_eligibility(&self, slot: u64) -> Result<(HlpYieldEligibility, u64)> {
        let base = self.base_hlp_vault.fee_srlp_shares(slot)?;
        let quote = self.quote_hlp_vault.fee_srlp_shares(slot)?;
        let left_out = (self.base_hlp_vault.srlp_shares - base) + (self.quote_hlp_vault.srlp_shares - quote);
        let eligibility = HlpYieldEligibility {
            srlp_supply: self
                .yield_eligible_srlp_supply()?
                .checked_sub(left_out)
                .ok_or(ErrorCode::SupplyUnderflow)?,
            base_hlp_srlp_shares: base,
            quote_hlp_srlp_shares: quote,
        };
        Ok((eligibility, left_out))
    }
}

impl Market {
    /// Current opposite-asset funding APR for one target-asset hLP vault.
    pub fn current_hlp_funding_apr_nad(&self, target_asset: MarketAsset) -> Result<u128> {
        Ok(match target_asset.opposite() {
            MarketAsset::Base => self.debt.base_borrow_apr_nad,
            MarketAsset::Quote => self.debt.quote_borrow_apr_nad,
        })
    }

    /// Twelve-hour funding APR signal used by hLP Stop Rate orders.
    pub fn hlp_funding_apr_ema_nad(&self, target_asset: MarketAsset) -> Result<u128> {
        let vault = match target_asset {
            MarketAsset::Base => &self.base_hlp_vault,
            MarketAsset::Quote => &self.quote_hlp_vault,
        };
        if vault.funding_apr_ema_last_slot == 0 {
            self.current_hlp_funding_apr_nad(target_asset)
        } else {
            Ok(vault.funding_apr_ema_nad)
        }
    }
}

impl Market {
    pub fn hlp_live_reserve(&self, asset: MarketAsset) -> Result<u128> {
        (self.base_hlp_vault.hlp_live_reserve(asset) as u128)
            .checked_add(self.quote_hlp_vault.hlp_live_reserve(asset) as u128)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    /// Indexed aggregate hLP funding debt denominated in `asset`. Base debt is
    /// carried by the quote hLP vault and quote debt by the base hLP vault.
    pub fn hlp_funding_debt(&self, asset: MarketAsset) -> Result<u128> {
        match asset {
            MarketAsset::Base => {
                Debt::shares_to_debt(self.quote_hlp_vault.debt_shares, self.debt.base_borrow_index_nad)
            }
            MarketAsset::Quote => {
                Debt::shares_to_debt(self.base_hlp_vault.debt_shares, self.debt.quote_borrow_index_nad)
            }
        }
    }

    /// Admission-only capacity for new hLP funding. Existing hLP debt does not
    /// reserve cash from ordinary withdrawals, borrows, or liquidations.
    pub fn hlp_funding_headroom(&self, asset: MarketAsset) -> Result<u64> {
        let (debt_shares, borrow_index_nad) = match asset {
            MarketAsset::Base => (self.quote_hlp_vault.debt_shares, self.debt.base_borrow_index_nad),
            MarketAsset::Quote => (self.base_hlp_vault.debt_shares, self.debt.quote_borrow_index_nad),
        };
        let cash = self.side(asset).reserves.cash_reserve as u128;
        // Debt conversion floors total shares. Solve the largest total share
        // count whose converted debt remains <= cash; subtracting floored raw
        // debt would overstate capacity when the next borrow rounds shares up.
        let max_total_shares = mul_div_ceil_u128(
            cash.checked_add(1).ok_or(ErrorCode::MarketMathOverflow)?,
            NAD as u128,
            borrow_index_nad,
        )?
        .checked_sub(1)
        .ok_or(ErrorCode::MarketMathOverflow)?;
        let available_shares = max_total_shares.saturating_sub(debt_shares);
        let headroom = mul_div_u128(available_shares, borrow_index_nad, NAD as u128)?;
        u64::try_from(headroom).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }
}

/// LP ownership frozen before an operation may mint or burn vault-owned srLP.
/// Funding entitlement is deliberately payment-time: ordinary srLP present at
/// this snapshot participates even if the debt accrued earlier, while a holder
/// that exited before the snapshot does not. Newly borrowed principal at the
/// same debt index cannot create interest. Inline settlement uses this
/// partition to prove that ordinary-plus-burned-MIN supply was conserved
/// across hLP rebalancing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HlpYieldEligibility {
    pub srlp_supply: u64,
    pub base_hlp_srlp_shares: u64,
    pub quote_hlp_srlp_shares: u64,
}

#[cfg(test)]
include!("../../../tests/support/hlp.rs");

#[cfg(test)]
mod tests {
    include!("../../../tests/transitions/liquidity_hlp.rs");
}
