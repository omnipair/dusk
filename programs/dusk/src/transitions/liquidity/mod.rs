mod hlp;

pub use hlp::*;

use crate::{
    constants::{
        BPS_DENOMINATOR, FIRST_DEPOSIT_PRICE_TOLERANCE_BPS, GUIDED_FIRST_DEPOSIT_PRICE_TOLERANCE_BPS, MIN_LIQUIDITY,
        PRICE_SCALE,
    },
    errors::ErrorCode,
    math::{ceil_div, mul_div_ceil_u128, mul_div_u128, Price, Rounding, SqrtU128},
    state::{Market, MarketAsset},
    transitions::{amm::ConcentratedCurvePoint, market_config::require_supported_launch_price},
};
use anchor_lang::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SwapCashFloors {
    pub(crate) base: u64,
    pub(crate) quote: u64,
}

impl SwapCashFloors {
    pub(crate) fn available(self, market: &Market) -> bool {
        market.base_side.reserves.cash_reserve >= self.base && market.quote_side.reserves.cash_reserve >= self.quote
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwapCashPolicy {
    Spot,
    /// Quote preparation only. Cannot be applied until bound to an exact
    /// liquidation debt allocation and checked against physical cash floors.
    LiquidationQuote,
    Borrow {
        asset: MarketAsset,
        amount: u64,
    },
    Decrease {
        debt_asset: MarketAsset,
        debt_shares: u128,
        debt_principal: u128,
    },
    Close {
        debt_asset: MarketAsset,
        /// The full position before this close, not the detached slice.
        debt_shares: u128,
        debt_principal: u128,
        shares_to_burn: u128,
        /// The whole position closes.
        full: bool,
    },
    Liquidate {
        debt_asset: MarketAsset,
        debt_shares: u128,
        debt_principal: u128,
    },
    /// Exact debt clearance bound to one ordinary or emergency liquidation.
    /// Principal repaid by this swap stays in the debt reserve as an internal
    /// offset; only fees, interest, rewards and surplus need physical cash.
    SettleLiquidation {
        debt_asset: MarketAsset,
        isolated: bool,
        full: bool,
        shares: u128,
        principal_removed: u64,
        debt_reduced: u64,
        repayment: u64,
        /// Most of the write-off junior absorbs first; the rest stays a pro
        /// rata reserve loss. An insolvent write-off caps it at the shortfall
        /// at the EMA price, so the sale's price impact, which the pool's
        /// inventory gains back, is shared by every LP. It is stated on the
        /// whole debt; settlement deducts the protocol's share of the
        /// written-off interest, which is not an LP loss. `None` books the
        /// whole write-off junior first.
        junior_loss_cap: Option<u64>,
    },
}

impl SwapCashPolicy {
    /// Vault rebuilds a trade pays rounding for (`SettlementRounding`). An
    /// opening or an increase also pays for the full close that follows, so a
    /// full close pays nothing and no position is too small to leave. A
    /// liquidation pays nothing either: no one can repeat it at will, and it
    /// must never fail on its size.
    pub(crate) fn settlements_paid(self) -> u64 {
        match self {
            Self::Spot | Self::Decrease { .. } | Self::Close { full: false, .. } => 1,
            Self::Borrow { .. } => 2,
            Self::Close { full: true, .. }
            | Self::LiquidationQuote
            | Self::Liquidate { .. }
            | Self::SettleLiquidation { .. } => 0,
        }
    }
}

pub(crate) fn reserve_for_srlp_mint_ceil(
    reserve_before: u64,
    srlp_supply_before: u64,
    srlp_amount: u64,
) -> Result<u64> {
    require!(srlp_supply_before > 0, ErrorCode::InsufficientLiquidity);
    let reserve_amount = ceil_div(
        (srlp_amount as u128)
            .checked_mul(reserve_before as u128)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        srlp_supply_before as u128,
    )
    .ok_or(ErrorCode::MarketMathOverflow)?;
    u64::try_from(reserve_amount).map_err(|_| ErrorCode::MarketMathOverflow.into())
}

/// What the srLP outside the active hLP vaults owns, at the mark: the
/// reserves less each active vault's equity valued at the mark and less its
/// recorded borrowed leg (`IntegratedCurveState::ownership_basis`, with each
/// vault's unpaid funding left with it), in market units, and the shares that
/// own it, a frozen vault's among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryBook {
    pub(crate) owners: u64,
    pub(crate) base_nad: u128,
    pub(crate) quote_nad: u128,
}

impl Market {
    /// The book an srLP entry or exit is priced against beside active hLP
    /// vaults. A vault's srLP claim follows the reserves on both axes while its
    /// debt does not, so between rebuilds a vault holds more or less of its
    /// borrowed asset than it owes, and the next swap settles the difference
    /// with the other srLP at the mark (`prepare_concentrated_hlp_transition_from_end`
    /// settles the active vaults against this book). Pro-rata reserves would
    /// hand an exit the part of the reserves that settlement owes the vault,
    /// and leave the rebuild under every later swap nothing to settle with.
    /// Priced against the book, an exit or entry is paid or charged what it
    /// would be right after a dust swap, but for funding a vault owes, which
    /// stays with it until a rebuild pays it; the book scales with its owners,
    /// so it never runs out under them; and the vaults' value at the mark is
    /// unchanged. A frozen vault is not rebuilt: its shares own the book with
    /// the ordinary ones, as they do in the rebuild.
    ///
    /// `None` prices the move against the reserves: with no active vault
    /// holding srLP, a dust swap settles nothing and the book is the reserves;
    /// and where the book has no positive amount of each asset there is no book
    /// to price against (an exit stays open).
    pub(crate) fn ordinary_book(&self) -> Result<Option<OrdinaryBook>> {
        let active = |target: MarketAsset| {
            let shares = match target {
                MarketAsset::Base => self.base_hlp_vault.srlp_shares,
                MarketAsset::Quote => self.quote_hlp_vault.srlp_shares,
            };
            if self.hlp_frozen(target) {
                0
            } else {
                shares
            }
        };
        let (base_active, quote_active) = (active(MarketAsset::Base), active(MarketAsset::Quote));
        if !self.amm.initialized || self.curve_wiped() || (base_active == 0 && quote_active == 0) {
            return Ok(None);
        }
        let Ok((state, mark)) = self.integrated_curve_state_with_mark_nad() else {
            return Ok(None);
        };
        let Ok((mut base_nad, mut quote_nad)) = state.ownership_basis() else {
            return Ok(None);
        };
        // Funding a vault owes stays with it until a rebuild pays it, as the
        // pricing inventory keeps it (`HlpCurveBasis`): the book carries each
        // active vault's recorded borrowed leg rather than its indexed debt,
        // at the mark (the state values that difference at the mark).
        let mut price = mark.map(|(_, price)| price);
        for (target, debt, leg) in [
            (
                MarketAsset::Base,
                state.base_hlp_quote_debt,
                self.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote),
            ),
            (
                MarketAsset::Quote,
                state.quote_hlp_base_debt,
                self.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base),
            ),
        ] {
            if active(target) == 0 {
                continue;
            }
            let borrowed = target.opposite();
            let leg = self.normalize_amount(u128::from(leg), self.side(borrowed).asset_decimals)?;
            let Some(funding) = debt.checked_sub(leg).filter(|funding| *funding > 0) else {
                continue;
            };
            // The state reads the mark only where a vault's claim differs from
            // its indexed debt; funding is valued at the mark either way.
            let price = match price {
                Some(price) => price,
                None => {
                    let geometry = self.oracle.runtime.geometry(self.amm.concentrated_curve_cache)?;
                    let mark = self.execution_spot_at(&geometry, self.ordinary_curve_point_nad()?)?;
                    *price.insert(mark)
                }
            };
            // Valued up, so the book never claims more of the target.
            let (book_target, book_borrowed, value) = match target {
                MarketAsset::Base => (
                    &mut base_nad,
                    &mut quote_nad,
                    mul_div_ceil_u128(funding, PRICE_SCALE, price)?,
                ),
                MarketAsset::Quote => (
                    &mut quote_nad,
                    &mut base_nad,
                    mul_div_ceil_u128(funding, price, PRICE_SCALE)?,
                ),
            };
            let Some(target_left) = book_target.checked_sub(value) else {
                return Ok(None);
            };
            *book_target = target_left;
            *book_borrowed = book_borrowed
                .checked_add(funding)
                .ok_or(ErrorCode::MarketMathOverflow)?;
        }
        if base_nad == 0 || quote_nad == 0 {
            return Ok(None);
        }
        let owners = self
            .base_side
            .shares
            .srlp_supply
            .checked_sub(base_active)
            .and_then(|value| value.checked_sub(quote_active))
            .ok_or(ErrorCode::SupplyUnderflow)?;
        require!(owners > 0, ErrorCode::SupplyUnderflow);
        Ok(Some(OrdinaryBook {
            owners,
            base_nad,
            quote_nad,
        }))
    }

    /// The book an srLP move is priced against, refused while a vault residual
    /// is pending and a swap could settle it (`share_move_needs_rebuild`).
    /// Priced against the book, a move would settle its slice of the residual
    /// at the current mark, which a report, a recenter or a ramp step can move
    /// before the next rebuild: a round trip across that move would take value
    /// from the other LPs and the vaults. A move given the vaults' srLP
    /// accounts rebuilds them first (`rebuild_for_share_move`) and passes
    /// `prefix`; without them it waits for any swap. With no residual the book
    /// is the reserves' share.
    pub(crate) fn ordinary_book_for_share_move(&self, prefix: bool) -> Result<Option<OrdinaryBook>> {
        let book = self.ordinary_book()?;
        require!(
            prefix || book.is_none() || !self.hlp_residual_pending()?,
            ErrorCode::HlpRebuildAccountsRequired
        );
        Ok(book)
    }

    /// An active vault's srLP claim on its borrowed asset differs from its
    /// recorded borrowed leg by more than one srLP share's claim and one atom,
    /// the resolution a rebuild leaves. A write-off, a close, an srLP entry
    /// beside a held bucket or a bucket release leaves such a residual until
    /// the next swap settles it at the mark; funding owed alone does not.
    pub(crate) fn hlp_residual_pending(&self) -> Result<bool> {
        let supply = u128::from(self.base_side.shares.srlp_supply);
        if supply == 0 {
            return Ok(false);
        }
        let reserves = self.curve_reserves_nad()?;
        for (target, vault) in [
            (MarketAsset::Base, self.base_hlp_vault),
            (MarketAsset::Quote, self.quote_hlp_vault),
        ] {
            if vault.srlp_shares == 0 || self.hlp_frozen(target) {
                continue;
            }
            let borrowed = target.opposite();
            let decimals = self.side(borrowed).asset_decimals;
            let reserve = match borrowed {
                MarketAsset::Base => reserves.base,
                MarketAsset::Quote => reserves.quote,
            };
            let claim = mul_div_u128(reserve, u128::from(vault.srlp_shares), supply)?;
            let leg = self.normalize_amount(u128::from(vault.hlp_live_reserve(borrowed)), decimals)?;
            let resolution = mul_div_ceil_u128(reserve, 1, supply)?
                .checked_add(self.normalize_amount(1, decimals)?)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            if claim.abs_diff(leg) > resolution {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Reserve atoms an srLP share is paid on exit, times `NAD`: its share of
    /// the ordinary book beside active vaults (what an exit given the hLP
    /// prefix is paid after it settles a pending residual), else of the
    /// reserves.
    pub(crate) fn srlp_exchange_rate_nad(&self, asset: MarketAsset) -> Result<u128> {
        let Some(book) = self.ordinary_book()? else {
            return self.side(asset).srlp_exchange_rate_nad();
        };
        let owned = match asset {
            MarketAsset::Base => book.base_nad,
            MarketAsset::Quote => book.quote_nad,
        };
        mul_div_u128(
            owned,
            crate::constants::NAD as u128,
            u128::from(book.owners)
                .checked_mul(self.normalize_amount(1, self.side(asset).asset_decimals)?)
                .ok_or(ErrorCode::MarketMathOverflow)?,
        )
    }

    /// No LP capital is in the pool: before the first deposit, or after the
    /// last LP left and the reset emptied the pool beside the locked minimum.
    /// The next deposit is a first deposit, priced by the launch rule.
    pub(crate) fn awaits_first_liquidity(&self) -> bool {
        self.base_side.shares.srlp_supply <= MIN_LIQUIDITY && !self.amm.initialized
    }

    /// The priced point a deposit or exit keeps the price of, scaled with the
    /// ordinary owners by `scale_hlp_pricing_point`. With no hLP vault and no
    /// unpriced remainder (`hlp_funding_*_pricing_offset_nad`) the point is
    /// the reserves, which every share move scales on their own price ray; an
    /// entry's bucket premium is on that ray and adds depth. Beside a vault
    /// the ordinary inventory leaves the ray: the vault's claims follow the
    /// reserves on both axes while its borrowed leg does not, and the hLP
    /// split books what a move adds to or leaves in the vault's opposite claim
    /// (its slice of an entrant's bucket premium, a hedge a write-off left
    /// stale) as vault equity at the reserve ratio. The point is kept there,
    /// so the price stays, and inventory beyond the owner-scaled point (the
    /// whole premium, rounding) stays unpriced remainder for the depth refill.
    fn share_move_pricing_point(&self) -> Result<Option<ConcentratedCurvePoint>> {
        let priced_in_full = self.amm.hlp_funding_base_pricing_offset_nad == 0
            && self.amm.hlp_funding_quote_pricing_offset_nad == 0
            && self.base_hlp_vault.holds_nothing()
            && self.quote_hlp_vault.holds_nothing();
        if priced_in_full || !self.amm.initialized || self.curve_wiped() {
            return Ok(None);
        }
        self.ordinary_curve_point_nad().map(Some)
    }

    /// Scales the priced point `before` with the ordinary shares that own it, on
    /// its price ray, and leaves the rest of the inventory unpriced. The point
    /// can be a small part of the inventory, so the remainder is what is left
    /// of the inventory and never scaled by itself: a rounding of it could move
    /// the price, or leave no point at all and refuse the exit.
    fn scale_hlp_pricing_point(&mut self, before: Option<ConcentratedCurvePoint>, supply_before: u64) -> Result<()> {
        let Some(point) = before else { return Ok(()) };
        // The last LP leaves no owner: the checkpoint resets the curve.
        if self.base_side.shares.srlp_supply == MIN_LIQUIDITY {
            return Ok(());
        }
        // Internal hedge mint/burn changes total srLP supply without changing
        // the cohort that owns the point.
        let hlp = self
            .base_hlp_vault
            .srlp_shares
            .checked_add(self.quote_hlp_vault.srlp_shares)
            .ok_or(ErrorCode::SupplyOverflow)?;
        let owners = |supply: u64| supply.checked_sub(hlp).ok_or(ErrorCode::SupplyUnderflow);
        let (before, after) = (
            u128::from(owners(supply_before)?),
            u128::from(owners(self.base_side.shares.srlp_supply)?),
        );
        self.preserve_hlp_pricing_point(ConcentratedCurvePoint {
            base_reserve: mul_div_u128(point.base_reserve, after, before)?,
            quote_reserve: mul_div_u128(point.quote_reserve, after, before)?,
        })
    }

    pub fn add_liquidity(
        &mut self,
        max_base_reserve_credit: u64,
        max_quote_reserve_credit: u64,
    ) -> Result<AddLiquidityReceipt> {
        self.add_liquidity_with(max_base_reserve_credit, max_quote_reserve_credit, false)
    }

    /// `add_liquidity`, where `prefix` says the instruction has the hLP
    /// prefix and has already rebuilt the vaults if a residual was pending
    /// (`rebuild_for_share_move`): what a rebuild leaves is rounding it cannot
    /// remove, priced as it is.
    pub(crate) fn add_liquidity_with(
        &mut self,
        max_base_reserve_credit: u64,
        max_quote_reserve_credit: u64,
        prefix: bool,
    ) -> Result<AddLiquidityReceipt> {
        // Principal added while a flash rescue is open would pass its vault by.
        require!(!self.hlp_flash_open(), ErrorCode::LiquidationSessionActive);
        let receipt = self.preview_add_liquidity_with(max_base_reserve_credit, max_quote_reserve_credit, prefix)?;
        let supply_before = self.base_side.shares.srlp_supply;
        let internal_mint_amount = receipt
            .srlp_supply
            .checked_sub(supply_before)
            .ok_or(ErrorCode::SupplyUnderflow)?;
        let seeded_price_e18 = if self.awaits_first_liquidity() {
            Some(self.first_deposit_seed_price(receipt.base_reserve_credit, receipt.quote_reserve_credit)?)
        } else {
            None
        };

        let priced = self.share_move_pricing_point()?;
        self.base_side.credit_reserve(receipt.base_reserve_credit, true)?;
        self.quote_side.credit_reserve(receipt.quote_reserve_credit, true)?;
        self.base_side.shares.mint(internal_mint_amount)?;
        self.quote_side.shares.mint(internal_mint_amount)?;
        self.scale_hlp_pricing_point(priced, supply_before)?;
        if seeded_price_e18.is_none() {
            self.record_spot_liquidity(None, internal_mint_amount, true);
        }
        self.base_side.assert_share_backing()?;
        self.quote_side.assert_share_backing()?;

        if supply_before == 0 {
            let creator_gross = receipt
                .srlp_supply
                .checked_sub(MIN_LIQUIDITY)
                .ok_or(ErrorCode::SupplyUnderflow)?;
            let seed = self.tranches.seed_from_creator(creator_gross, receipt.srlp_supply)?;
            self.synchronize_tranche_income();
            require_eq!(creator_gross - seed, receipt.srlp_amount, ErrorCode::BrokenInvariant);
        }
        if let Some(seeded_price_e18) = seeded_price_e18 {
            if self.amm.launch_reference_price_e18 == 0 {
                self.amm.launch_reference_price_e18 = seeded_price_e18;
            }
            self.initial_liquidity_authority = Pubkey::default();
        }

        Ok(receipt)
    }

    pub(crate) fn preview_add_liquidity_with(
        &self,
        mut max_base_reserve_credit: u64,
        mut max_quote_reserve_credit: u64,
        prefix: bool,
    ) -> Result<AddLiquidityReceipt> {
        self.require_no_interest_deficit()?;
        // The curve prices a frozen vault as the reserves it held at freeze,
        // while its srLP claims a part of the reserves that follows every trade.
        // Liquidity that joins where a push has moved them apart, and leaves
        // where they meet again, takes the difference from the other LPs. An
        // exit there loses it instead, so exits stay open. Deposits wait for the
        // vault's close, which anyone can make.
        require!(self.amm.frozen_hlp_mask == 0, ErrorCode::HlpSettlementUnavailable);
        require!(
            max_base_reserve_credit > 0 && max_quote_reserve_credit > 0,
            ErrorCode::AmountZero
        );
        // Credited interest belongs to the holders of record and is outside
        // curve reserves. New principal cannot buy it through reserve units.
        let base_reserve_before = self.curve_reserve(MarketAsset::Base)?;
        let quote_reserve_before = self.curve_reserve(MarketAsset::Quote)?;
        if base_reserve_before > 0 || quote_reserve_before > 0 {
            require!(
                base_reserve_before > 0 && quote_reserve_before > 0,
                ErrorCode::InsufficientLiquidity
            );
        }

        // Guided first liquidity has no caller-selected initial price. The
        // authenticated observation fixes the ratio; both arguments are caps.
        // Round the base down and the required quote up to whole token atoms.
        let first = self.awaits_first_liquidity();
        if first && self.oracle.policy.lambda_bps > 0 {
            let price = self.oracle.runtime.observation()?.price_e18;
            require!(price > 0, ErrorCode::InvalidSettlementPrice);
            let quote = self.normalize_amount(u128::from(max_quote_reserve_credit), self.quote_side.asset_decimals)?;
            // A limit beyond u128 leaves the caller's base cap binding.
            let base_limit = Price::amount_for(quote, price, Rounding::Down).unwrap_or(u128::MAX);
            let base_cap = self.normalize_amount(u128::from(max_base_reserve_credit), self.base_side.asset_decimals)?;
            max_base_reserve_credit =
                self.denormalize_amount_floor(base_limit.min(base_cap), self.base_side.asset_decimals)?;
            let base = self.normalize_amount(u128::from(max_base_reserve_credit), self.base_side.asset_decimals)?;
            max_quote_reserve_credit = self.denormalize_amount_ceil(
                Price::value_at(base, price, Rounding::Up)?,
                self.quote_side.asset_decimals,
            )?;
            require!(
                max_base_reserve_credit > 0 && max_quote_reserve_credit > 0,
                ErrorCode::AmountZero
            );
        } else if first && self.amm.launch_reference_price_e18 > 0 {
            // A launch price fixes the ratio too: the base cap is deposited
            // with its rounded-up cost in quote, unless the quote cap is
            // lower. `add_liquidity` accepts one atom less than that cost.
            max_quote_reserve_credit =
                max_quote_reserve_credit.min(self.first_deposit_quote_credit(max_base_reserve_credit)?);
        }

        // Beside active vaults an entry buys a share of the ordinary book, as an
        // exit is paid one (`ordinary_book`): the shares round down and the
        // credits up.
        let book = if first {
            None
        } else {
            self.ordinary_book_for_share_move(prefix)?
        };
        let srlp_amount = match book {
            Some(book) => {
                let shares = |amount: u64, decimals: u8, owned: u128| -> Result<u128> {
                    mul_div_u128(
                        self.normalize_amount(u128::from(amount), decimals)?,
                        u128::from(book.owners),
                        owned,
                    )
                };
                u64::try_from(
                    shares(max_base_reserve_credit, self.base_side.asset_decimals, book.base_nad)?.min(shares(
                        max_quote_reserve_credit,
                        self.quote_side.asset_decimals,
                        book.quote_nad,
                    )?),
                )
                .map_err(|_| ErrorCode::SupplyOverflow)?
            }
            None => self.srlp_for_deposit(
                base_reserve_before,
                quote_reserve_before,
                max_base_reserve_credit,
                max_quote_reserve_credit,
            )?,
        };
        require!(srlp_amount > 0, ErrorCode::SlippageExceeded);

        let (base_reserve_credit, quote_reserve_credit) = if first {
            self.first_deposit_seed_price(max_base_reserve_credit, max_quote_reserve_credit)?;
            (max_base_reserve_credit, max_quote_reserve_credit)
        } else {
            let supply_before = self.base_side.shares.srlp_supply;
            let (base_reserve_credit, quote_reserve_credit) = match book {
                Some(book) => {
                    let credit = |owned: u128, decimals: u8| -> Result<u64> {
                        self.denormalize_amount_ceil(
                            mul_div_ceil_u128(owned, u128::from(srlp_amount), u128::from(book.owners))?,
                            decimals,
                        )
                    };
                    (
                        credit(book.base_nad, self.base_side.asset_decimals)?,
                        credit(book.quote_nad, self.quote_side.asset_decimals)?,
                    )
                }
                None => (
                    reserve_for_srlp_mint_ceil(base_reserve_before, supply_before, srlp_amount)?,
                    reserve_for_srlp_mint_ceil(quote_reserve_before, supply_before, srlp_amount)?,
                ),
            };
            require_gte!(
                max_base_reserve_credit,
                base_reserve_credit,
                ErrorCode::SlippageExceeded
            );
            require_gte!(
                max_quote_reserve_credit,
                quote_reserve_credit,
                ErrorCode::SlippageExceeded
            );
            (base_reserve_credit, quote_reserve_credit)
        };
        require!(
            base_reserve_credit > 0 && quote_reserve_credit > 0,
            ErrorCode::AmountZero
        );
        // Retained surcharge awaiting a recenter belongs to the holders of
        // record, and exits exclude it until a recenter deploys it into the
        // curve reserves. The credits above buy curve reserves only, so the
        // new shares are valued including the bucket: an entrant pays for
        // its slice on entry and recovers it when the bucket is deployed.
        let srlp_amount = match self.protected_recenter_value(MarketAsset::Quote, true)? {
            Some((reserve_value, bucket_value)) if !first => {
                let total_value = reserve_value
                    .checked_add(bucket_value)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                let shares = u64::try_from(mul_div_u128(u128::from(srlp_amount), reserve_value, total_value)?)
                    .map_err(|_| ErrorCode::MarketMathOverflow)?;
                require!(shares > 0, ErrorCode::SlippageExceeded);
                shares
            }
            _ => srlp_amount,
        };

        let internal_mint_amount = if self.base_side.shares.srlp_supply == 0 {
            srlp_amount
                .checked_add(MIN_LIQUIDITY)
                .ok_or(ErrorCode::SupplyOverflow)?
        } else {
            srlp_amount
        };
        let srlp_supply = self
            .base_side
            .shares
            .srlp_supply
            .checked_add(internal_mint_amount)
            .ok_or(ErrorCode::SupplyOverflow)?;

        let srlp_amount = if self.base_side.shares.srlp_supply == 0 {
            let seed = srlp_amount / 1_000 + u64::from(!srlp_amount.is_multiple_of(1_000));
            let creator_amount = srlp_amount.checked_sub(seed).ok_or(ErrorCode::SupplyUnderflow)?;
            // The rounded-up junior seed can take the whole share; the first
            // depositor must still receive redeemable srLP.
            require!(creator_amount > 0, ErrorCode::SlippageExceeded);
            creator_amount
        } else {
            srlp_amount
        };
        Ok(AddLiquidityReceipt {
            base_reserve_credit,
            quote_reserve_credit,
            srlp_amount,
            srlp_supply,
        })
    }

    /// The price a first deposit seeds, once its launch price is checked. The
    /// launch price is the bootstrap reference, which the quote must pay to
    /// the atom: its rounded-up cost, or one atom less, at a price within
    /// `FIRST_DEPOSIT_PRICE_TOLERANCE_BPS` of the reference. A guided market
    /// launches at the oracle price, and its seeded price must lie within
    /// `GUIDED_FIRST_DEPOSIT_PRICE_TOLERANCE_BPS` of it. Any other market
    /// launches at the deposit's own price. Each must be a supported launch
    /// price.
    fn first_deposit_seed_price(&self, base_credit: u64, quote_credit: u64) -> Result<u128> {
        let base_nad = self.normalize_amount(u128::from(base_credit), self.base_side.asset_decimals)?;
        let quote_nad = self.normalize_amount(u128::from(quote_credit), self.quote_side.asset_decimals)?;
        let price = Price::from_reserves(quote_nad, base_nad, Rounding::Down)?;
        require!(price > 0, ErrorCode::InvalidSettlementPrice);
        // One quote atom is a large share of a dust deposit's cost: it could
        // seed the market far from its launch price, with launch fee progress
        // already counted. A deposit that
        // sets its own price is its own reference, at zero tolerance.
        let (launch_price_e18, tolerance_bps) = if self.amm.launch_reference_price_e18 > 0 {
            let required = self.first_deposit_quote_credit(base_credit)?;
            require!(
                quote_credit <= required && quote_credit.saturating_add(1) >= required,
                ErrorCode::InvalidSettlementPrice
            );
            (self.amm.launch_reference_price_e18, FIRST_DEPOSIT_PRICE_TOLERANCE_BPS)
        } else if self.oracle.policy.lambda_bps > 0 {
            (
                self.oracle.runtime.observation()?.price_e18,
                GUIDED_FIRST_DEPOSIT_PRICE_TOLERANCE_BPS,
            )
        } else {
            (price, 0)
        };
        require_supported_launch_price(launch_price_e18)?;
        let tolerance = mul_div_u128(launch_price_e18, u128::from(tolerance_bps), u128::from(BPS_DENOMINATOR))?;
        require!(
            price.abs_diff(launch_price_e18) <= tolerance,
            ErrorCode::InvalidSettlementPrice
        );
        Ok(price)
    }

    /// Quote atoms that buy `base_credit` base atoms at the launch price:
    /// `ceil(base * price / PRICE_SCALE)` on normalized amounts, rounded up
    /// to whole quote atoms.
    fn first_deposit_quote_credit(&self, base_credit: u64) -> Result<u64> {
        let base = self.normalize_amount(u128::from(base_credit), self.base_side.asset_decimals)?;
        let quote = Price::value_at(base, self.amm.launch_reference_price_e18, Rounding::Up)?;
        self.denormalize_amount_ceil(quote, self.quote_side.asset_decimals)
    }

    /// srLP supply that earns swap fees and interest: total supply less
    /// directly burned (forfeited) units.
    pub(crate) fn yield_eligible_srlp_supply(&self) -> Result<u64> {
        self.base_side
            .shares
            .srlp_supply
            .checked_sub(self.base_side.shares.forfeited_srlp_supply)
            .ok_or_else(|| ErrorCode::SupplyUnderflow.into())
    }

    /// Recognize srLP burned directly through Token-2022. Every Dusk path
    /// keeps `srlp_supply == live mint supply + MIN_LIQUIDITY + junior
    /// reserve shares + forfeited units` between instructions, so a smaller
    /// live supply identifies a direct burn. The burned principal is
    /// forfeited and stays in `srlp_supply`; only future yield stops
    /// accruing to it. Indexes are carried forward over the old denominator
    /// first, so growth booked before this call is not reassigned. A live
    /// supply above the identity is never treated as a burn.
    pub(crate) fn reconcile_live_srlp_supply(&mut self, live_mint_supply: u64) -> Result<()> {
        let supply = self.base_side.shares.srlp_supply;
        if supply == 0 {
            return Ok(());
        }
        let accounted = live_mint_supply
            .checked_add(MIN_LIQUIDITY)
            .and_then(|value| value.checked_add(self.tranches.junior_reserve_shares))
            .and_then(|value| value.checked_add(self.base_side.shares.forfeited_srlp_supply))
            .ok_or(ErrorCode::SupplyOverflow)?;
        if supply <= accounted {
            return Ok(());
        }
        let burned = supply - accounted;
        self.base_side.carry_forward_swap_fees()?;
        self.quote_side.carry_forward_swap_fees()?;
        for side in [&mut self.base_side, &mut self.quote_side] {
            side.shares.forfeited_srlp_supply = side
                .shares
                .forfeited_srlp_supply
                .checked_add(burned)
                .ok_or(ErrorCode::SupplyOverflow)?;
        }
        Ok(())
    }

    pub fn remove_liquidity(&mut self, srlp_amount: u64) -> Result<RemoveLiquidityReceipt> {
        self.remove_liquidity_with(srlp_amount, false)
    }

    /// `remove_liquidity`, with `prefix` as in `add_liquidity_with`.
    pub(crate) fn remove_liquidity_with(&mut self, srlp_amount: u64, prefix: bool) -> Result<RemoveLiquidityReceipt> {
        let supply_before = self.base_side.shares.srlp_supply;
        require!(srlp_amount > 0, ErrorCode::AmountZero);
        require_eq!(
            self.base_side.shares.srlp_supply,
            self.quote_side.shares.srlp_supply,
            ErrorCode::BrokenInvariant
        );

        // Its share of the ordinary book beside active vaults, else of the
        // reserves (`ordinary_book`); either rounds down.
        let (base_amount_out, quote_amount_out) = match self.ordinary_book_for_share_move(prefix)? {
            Some(book) => {
                require_gte!(book.owners, srlp_amount, ErrorCode::InsufficientBalance);
                let share = |amount: u128, decimals: u8| -> Result<u64> {
                    self.denormalize_amount_floor(
                        mul_div_u128(amount, u128::from(srlp_amount), u128::from(book.owners))?,
                        decimals,
                    )
                };
                (
                    share(book.base_nad, self.base_side.asset_decimals)?,
                    share(book.quote_nad, self.quote_side.asset_decimals)?,
                )
            }
            None => (
                self.base_side
                    .shares
                    .reserve_for_burn(self.curve_reserve(MarketAsset::Base)?, srlp_amount)?,
                self.quote_side
                    .shares
                    .reserve_for_burn(self.curve_reserve(MarketAsset::Quote)?, srlp_amount)?,
            ),
        };
        require_gte!(
            self.base_side.reserves.cash_reserve,
            base_amount_out,
            ErrorCode::InsufficientLiquidity
        );
        require_gte!(
            self.quote_side.reserves.cash_reserve,
            quote_amount_out,
            ErrorCode::InsufficientLiquidity
        );

        let priced = self.share_move_pricing_point()?;
        self.base_side.debit_reserve(base_amount_out, true)?;
        self.quote_side.debit_reserve(quote_amount_out, true)?;
        self.base_side.shares.burn(srlp_amount)?;
        self.quote_side.shares.burn(srlp_amount)?;
        self.scale_frozen_hlp_carve_out(supply_before)?;
        self.record_spot_liquidity(None, srlp_amount, false);
        self.scale_hlp_pricing_point(priced, supply_before)?;
        self.base_side.assert_share_backing()?;
        self.quote_side.assert_share_backing()?;

        // The instruction checkpoints the departing holder before this burn.
        // Once only the permanently burned minimum remains in the ordinary
        // srLP interest lane, discard its sub-atom carry so a later srLP
        // cohort cannot inherit a fraction left by the prior cohort.
        let ordinary_supply = self
            .yield_eligible_srlp_supply()?
            .saturating_sub(self.tranches.junior_reserve_shares)
            .saturating_sub(self.base_hlp_vault.srlp_shares)
            .saturating_sub(self.quote_hlp_vault.srlp_shares);
        if ordinary_supply <= MIN_LIQUIDITY {
            self.base_side.fees.interest_growth_remainder_scaled = 0;
            self.quote_side.fees.interest_growth_remainder_scaled = 0;
        }

        Ok(RemoveLiquidityReceipt {
            srlp_amount,
            base_amount_out,
            quote_amount_out,
            srlp_supply: self.base_side.shares.srlp_supply,
        })
    }

    /// Retained recenter surcharge and the curve reserve value that new LP
    /// ownership is priced against, both in `numeraire` units at the
    /// executable price. An srLP entry buys both reserve sides; an hLP entry
    /// buys srLP with target-side backing alone and borrows the other side.
    /// Reserve value rounds down and bucket value up, so callers price new
    /// ownership in the pool's favour. `None` while nothing is retained.
    pub(crate) fn protected_recenter_value(
        &self,
        numeraire: MarketAsset,
        both_sides: bool,
    ) -> Result<Option<(u128, u128)>> {
        let base_bucket = self.base_side.reserves.protected_recenter_reserve;
        let quote_bucket = self.quote_side.reserves.protected_recenter_reserve;
        if base_bucket == 0 && quote_bucket == 0 {
            return Ok(None);
        }
        let reserves = self.curve_reserves_nad()?;
        require!(
            reserves.base > 0 && reserves.quote > 0,
            ErrorCode::InsufficientLiquidity
        );
        let price = match self.current_concentrated_spot_price_e18()? {
            Some(price) => price,
            None => Price::from_reserves(reserves.quote, reserves.base, Rounding::Down)?,
        };
        require!(price > 0, ErrorCode::InvalidSettlementPrice);
        let base_bucket = self.normalize_amount(u128::from(base_bucket), self.base_side.asset_decimals)?;
        let quote_bucket = self.normalize_amount(u128::from(quote_bucket), self.quote_side.asset_decimals)?;
        // Converts the other asset into numeraire units.
        let (own_reserve, other_reserve, own_bucket, other_bucket, numerator, denominator) = match numeraire {
            MarketAsset::Base => (
                reserves.base,
                reserves.quote,
                base_bucket,
                quote_bucket,
                PRICE_SCALE,
                price,
            ),
            MarketAsset::Quote => (
                reserves.quote,
                reserves.base,
                quote_bucket,
                base_bucket,
                price,
                PRICE_SCALE,
            ),
        };
        let reserve_value = if both_sides {
            own_reserve
                .checked_add(mul_div_u128(other_reserve, numerator, denominator)?)
                .ok_or(ErrorCode::MarketMathOverflow)?
        } else {
            own_reserve
        };
        let bucket_value = own_bucket
            .checked_add(mul_div_ceil_u128(other_bucket, numerator, denominator)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(Some((reserve_value, bucket_value)))
    }

    pub(crate) fn srlp_for_deposit(
        &self,
        base_reserve_before: u64,
        quote_reserve_before: u64,
        base_amount: u64,
        quote_amount: u64,
    ) -> Result<u64> {
        require_eq!(
            self.base_side.shares.srlp_supply,
            self.quote_side.shares.srlp_supply,
            ErrorCode::BrokenInvariant
        );
        if self.awaits_first_liquidity() {
            // sqrt(amount0_in * amount1_in) - MINIMUM_LIQUIDITY
            // MINIMUM_LIQUIDITY = 1000
            // 9 decimals: 1000 / 10^9 = 1e-6 full LP tokens
            // 1000 units are burned permanently.
            // This burn (~1e-6 of supply) is larger than Uniswap V2's 1e-15 burn (with 18 decimals),
            // but still negligible for users and significantly raises the cost of share inflation attacks.
            return (base_amount as u128)
                .checked_mul(quote_amount as u128)
                .ok_or(ErrorCode::LiquidityMathOverflow)?
                .sqrt()
                .ok_or(ErrorCode::LiquiditySqrtOverflow)?
                .checked_sub(MIN_LIQUIDITY as u128)
                .ok_or(ErrorCode::LiquidityUnderflow)?
                .try_into()
                .map_err(|_| ErrorCode::LiquidityConversionOverflow.into());
        }
        let base_srlp = self
            .base_side
            .shares
            .shares_for_deposit(u128::from(base_reserve_before), base_amount)?;
        let quote_srlp = self
            .quote_side
            .shares
            .shares_for_deposit(u128::from(quote_reserve_before), quote_amount)?;
        Ok(base_srlp.min(quote_srlp))
    }
}

pub struct AddLiquidityReceipt {
    pub base_reserve_credit: u64,
    pub quote_reserve_credit: u64,
    pub srlp_amount: u64,
    pub srlp_supply: u64,
}

pub struct RemoveLiquidityReceipt {
    pub srlp_amount: u64,
    pub base_amount_out: u64,
    pub quote_amount_out: u64,
    pub srlp_supply: u64,
}

#[cfg(test)]
mod direct_srlp_burn_tests {
    include!("../../tests/transitions/srlp_direct_burn.rs");
}
