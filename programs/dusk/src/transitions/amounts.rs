use anchor_lang::prelude::*;

use crate::{
    constants::{MAX_AMOUNT_SCALE_GAP, MIN_AMOUNT_DECIMALS},
    errors::ErrorCode,
    math::rescale_amount,
    state::Market,
};

impl Market {
    fn amount_scale(base_decimals: u8, quote_decimals: u8) -> u8 {
        MIN_AMOUNT_DECIMALS.max(base_decimals).max(quote_decimals)
    }

    /// Market creation rejects a mint pair whose decimals are too far apart
    /// for the amount scale to hold every token amount of the less precise
    /// mint (DUSK-102). Equal-precision mints pass at any decimals.
    pub fn validate_amount_scale(base_decimals: u8, quote_decimals: u8) -> Result<()> {
        let gap = Self::amount_scale(base_decimals, quote_decimals) - base_decimals.min(quote_decimals);
        require_gte!(MAX_AMOUNT_SCALE_GAP, gap, ErrorCode::UnsupportedAssetDecimals);
        Ok(())
    }

    // Both assets use one immutable quantity scale. Raising it to the more
    // precise mint preserves every token atom; ratios remain NAD and prices
    // use `PRICE_SCALE`.
    // Only the current layout stores amounts at this scale, so an account at
    // any other layout is rejected here, before a quantity is read at it.
    pub(crate) fn amount_decimals(&self) -> Result<u8> {
        self.assert_current_version()?;
        Ok(Self::amount_scale(
            self.base_side.asset_decimals,
            self.quote_side.asset_decimals,
        ))
    }

    pub(crate) fn normalize_amount(&self, amount: u128, asset_decimals: u8) -> Result<u128> {
        rescale_amount(amount, asset_decimals, self.amount_decimals()?, false)
    }

    pub(crate) fn denormalize_amount_floor(&self, amount: u128, asset_decimals: u8) -> Result<u64> {
        let raw = rescale_amount(amount, self.amount_decimals()?, asset_decimals, false)?;
        u64::try_from(raw).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }

    pub(crate) fn denormalize_amount_ceil(&self, amount: u128, asset_decimals: u8) -> Result<u64> {
        let raw = rescale_amount(amount, self.amount_decimals()?, asset_decimals, true)?;
        u64::try_from(raw).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }
}

#[cfg(test)]
mod tests {
    include!("../tests/transitions/amounts.rs");
}

#[cfg(test)]
mod precision_acceptance_tests {
    include!("../tests/transitions/amount_precision.rs");
}
