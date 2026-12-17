use anchor_lang::prelude::*;

use crate::{
    constants::JUNIOR_MIN_PERMANENT_RECEIPTS,
    errors::ErrorCode,
    math::{mul_div_ceil_u128, mul_div_u128},
    state::TrancheCapital,
};

// Fixed Borsh layout, batched to avoid five tiny I/O calls on every swap.
#[cfg(not(feature = "idl-build"))]
impl AnchorSerialize for TrancheCapital {
    fn serialize<W: std::io::Write>(&self, writer: &mut W) -> std::io::Result<()> {
        let mut bytes = [0; Self::INIT_SPACE];
        for (i, value) in [
            self.junior_reserve_shares,
            self.junior_receipt_supply,
            self.permanent_receipts,
            self.queued_receipts,
            self.generation,
        ]
        .into_iter()
        .enumerate()
        {
            bytes[i * 8..i * 8 + 8].copy_from_slice(&value.to_le_bytes());
        }
        bytes[40..56].copy_from_slice(&self.overburned_loss_value.to_le_bytes());
        bytes[56..64].copy_from_slice(&self.junior_compound_carry_q64.to_le_bytes());
        bytes[64..72].copy_from_slice(&self.restricted_slots.to_le_bytes());
        bytes[72..80].copy_from_slice(&self.restricted_since.to_le_bytes());
        bytes[80..82].copy_from_slice(&self.opening_receipt_padding.to_le_bytes());
        writer.write_all(&bytes)
    }
}

#[cfg(not(feature = "idl-build"))]
impl AnchorDeserialize for TrancheCapital {
    fn deserialize_reader<R: std::io::Read>(reader: &mut R) -> std::io::Result<Self> {
        let mut bytes = [0; Self::INIT_SPACE];
        reader.read_exact(&mut bytes)?;
        let field = |i: usize| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().expect("fixed-width field"));
        Ok(Self {
            junior_reserve_shares: field(0),
            junior_receipt_supply: field(1),
            permanent_receipts: field(2),
            queued_receipts: field(3),
            generation: field(4),
            overburned_loss_value: u128::from_le_bytes(bytes[40..56].try_into().expect("fixed-width field")),
            junior_compound_carry_q64: u64::from_le_bytes(bytes[56..64].try_into().expect("fixed-width field")),
            restricted_slots: u64::from_le_bytes(bytes[64..72].try_into().expect("fixed-width field")),
            restricted_since: u64::from_le_bytes(bytes[72..80].try_into().expect("fixed-width field")),
            opening_receipt_padding: u16::from_le_bytes(bytes[80..82].try_into().expect("fixed-width field")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrancheLoss {
    pub reserve_shares_burned: u64,
    pub junior_value_before: u128,
    pub senior_loss_value: u128,
    pub junior_wiped: bool,
}

impl TrancheCapital {
    /// Restricted slots up to `slot`, including an interval still open.
    pub fn restricted_slots_at(&self, slot: u64) -> Result<u64> {
        let open = match self.restricted_since {
            0 => 0,
            since => slot.saturating_sub(since - 1),
        };
        self.restricted_slots
            .checked_add(open)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    pub fn validate(&self, total_reserve_shares: u64) -> Result<()> {
        require!(
            self.junior_reserve_shares <= total_reserve_shares,
            ErrorCode::BrokenInvariant
        );
        require!(
            self.permanent_receipts <= self.junior_receipt_supply,
            ErrorCode::BrokenInvariant
        );
        require!(
            self.queued_receipts <= self.junior_receipt_supply - self.permanent_receipts,
            ErrorCode::BrokenInvariant
        );
        require!(
            self.junior_reserve_shares == 0 || self.junior_receipt_supply > 0,
            ErrorCode::BrokenInvariant
        );
        Ok(())
    }

    pub fn senior_reserve_shares(&self, total_reserve_shares: u64) -> Result<u64> {
        total_reserve_shares
            .checked_sub(self.junior_reserve_shares)
            .ok_or_else(|| ErrorCode::BrokenInvariant.into())
    }

    pub fn junior_value(&self, total_funded_value: u128, total_reserve_shares: u64) -> Result<u128> {
        self.validate(total_reserve_shares)?;
        if total_reserve_shares == 0 {
            return Ok(0);
        }
        mul_div_u128(
            total_funded_value,
            self.junior_reserve_shares as u128,
            total_reserve_shares as u128,
        )
    }

    /// Shift an existing senior claim to junior without moving either asset.
    /// The instruction must burn exactly `reserve_shares` senior tokens and
    /// mint the returned number of current-generation junior tokens.
    ///
    /// The first holder entry of a rolled-over generation must bring more
    /// than `JUNIOR_MIN_PERMANENT_RECEIPTS` reserve shares, and that many of
    /// its receipts are locked to the permanent seed; the rest are returned.
    /// A one-atom first mover therefore cannot own the generation's whole
    /// income lane or price later entrants against a dust receipt supply.
    pub fn enter(&mut self, reserve_shares: u64, total_reserve_shares: u64) -> Result<u64> {
        let first_entry = self.junior_receipt_supply == 0;
        if !(first_entry && self.generation > 0) {
            return self.issue(reserve_shares, total_reserve_shares);
        }
        let minimum = JUNIOR_MIN_PERMANENT_RECEIPTS;
        require_gt!(reserve_shares, minimum, ErrorCode::InsufficientLiquidity);
        let receipts = self.issue(reserve_shares, total_reserve_shares)?;
        self.permanent_receipts = self
            .permanent_receipts
            .checked_add(minimum)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(receipts - minimum)
    }

    /// Issue receipts that all belong to the permanent seed (the genesis seed
    /// and seed reinvestment). When this is a generation's first entry, the
    /// supply is padded with virtual permanent receipts up to
    /// `JUNIOR_MIN_PERMANENT_RECEIPTS`: no holder exists yet to dilute, and
    /// later entrants then price against a supply compounding cannot make
    /// coarse. Returns the receipts issued, padding included.
    pub fn enter_permanent(&mut self, reserve_shares: u64, total_reserve_shares: u64) -> Result<u64> {
        let first_entry = self.junior_receipt_supply == 0;
        let receipts = self.issue(reserve_shares, total_reserve_shares)?;
        let padding = if first_entry {
            JUNIOR_MIN_PERMANENT_RECEIPTS.saturating_sub(receipts)
        } else {
            0
        };
        if first_entry {
            self.opening_receipt_padding = u16::try_from(padding).map_err(|_| ErrorCode::MarketMathOverflow)?;
        }
        let issued = receipts.checked_add(padding).ok_or(ErrorCode::MarketMathOverflow)?;
        self.junior_receipt_supply = self
            .junior_receipt_supply
            .checked_add(padding)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.permanent_receipts = self
            .permanent_receipts
            .checked_add(issued)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(issued)
    }

    fn issue(&mut self, reserve_shares: u64, total_reserve_shares: u64) -> Result<u64> {
        self.validate(total_reserve_shares)?;
        require!(reserve_shares > 0, ErrorCode::AmountZero);
        require_gte!(
            self.senior_reserve_shares(total_reserve_shares)?,
            reserve_shares,
            ErrorCode::InsufficientBalance
        );
        let receipts = if self.junior_receipt_supply == 0 {
            reserve_shares
        } else {
            // A wiped generation must be archived before recapitalization.
            require!(self.junior_reserve_shares > 0, ErrorCode::InvalidArgument);
            u64::try_from(mul_div_u128(
                reserve_shares as u128,
                self.junior_receipt_supply as u128,
                self.junior_reserve_shares as u128,
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?
        };
        require!(receipts > 0, ErrorCode::AmountZero);
        let backing = self
            .junior_reserve_shares
            .checked_add(reserve_shares)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let supply = self
            .junior_receipt_supply
            .checked_add(receipts)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.junior_reserve_shares = backing;
        self.junior_receipt_supply = supply;
        Ok(receipts)
    }

    /// Bootstrap from the creator's already funded senior allocation. The
    /// returned reserve shares are withheld from the creator's senior mint.
    pub fn seed_from_creator(&mut self, creator_reserve_shares: u64, total_reserve_shares: u64) -> Result<u64> {
        require!(
            self.junior_receipt_supply == 0 && self.generation == 0,
            ErrorCode::InvalidArgument
        );
        require!(creator_reserve_shares > 0, ErrorCode::AmountZero);
        let seed = creator_reserve_shares / 1_000 + u64::from(!creator_reserve_shares.is_multiple_of(1_000));
        self.enter_permanent(seed, total_reserve_shares)?;
        Ok(seed)
    }

    /// Move already-issued junior receipts to the permanent owner. Their SPL
    /// tokens are burned by the instruction; the funded virtual receipts stay
    /// in supply, so neither backing nor the other holders' prices changes.
    pub fn pay_seed_fee(&mut self, receipts: u64) -> Result<()> {
        let available = self
            .junior_receipt_supply
            .checked_sub(self.permanent_receipts)
            .and_then(|value| value.checked_sub(self.queued_receipts))
            .ok_or(ErrorCode::BrokenInvariant)?;
        require_gte!(available, receipts, ErrorCode::InsufficientBalance);
        self.permanent_receipts = self
            .permanent_receipts
            .checked_add(receipts)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(())
    }

    /// Convert a paid, executable exit. Escrow prevents the receipt from also
    /// being transferred or used by another request. Cash never changes here.
    pub fn convert_queued(&mut self, receipts: u64) -> Result<u64> {
        require!(receipts > 0, ErrorCode::AmountZero);
        // A wiped generation keeps its queued receipts in supply until
        // initialize_junior archives it; burn_retired_junior then burns them.
        // Converting them here could empty the supply, after which the wiped
        // generation could never be archived and new entrants would join it.
        require!(self.junior_reserve_shares > 0, ErrorCode::InvalidArgument);
        require_gte!(self.queued_receipts, receipts, ErrorCode::InsufficientBalance);
        require!(
            self.permanent_receipts <= self.junior_receipt_supply
                && self.queued_receipts <= self.junior_receipt_supply - self.permanent_receipts,
            ErrorCode::BrokenInvariant
        );
        let reserve_shares = u64::try_from(mul_div_u128(
            receipts as u128,
            self.junior_reserve_shares as u128,
            self.junior_receipt_supply as u128,
        )?)
        .map_err(|_| ErrorCode::MarketMathOverflow)?;
        // Worthless receipts can still be burned, preserving the holder's
        // separately checkpointed income rights in the retired generation.
        self.queued_receipts -= receipts;
        self.junior_receipt_supply -= receipts;
        self.junior_reserve_shares -= reserve_shares;
        Ok(reserve_shares)
    }

    /// Apply the residual funded credit loss to junior, then senior. Values use one shared
    /// market numeraire; applying a base loss consumes the same junior budget
    /// subsequently available to quote losses. Unpaid interest is excluded.
    pub fn absorb_loss(
        &mut self,
        funded_value_before: u128,
        loss_value: u128,
        total_reserve_shares: &mut u64,
    ) -> Result<TrancheLoss> {
        self.validate(*total_reserve_shares)?;
        require!(loss_value <= funded_value_before, ErrorCode::InvalidArgument);
        let junior_value_before = self.junior_value(funded_value_before, *total_reserve_shares)?;
        // A whole-share burn rounds up. Value already over-burned by earlier
        // events covers this loss first, so a loss split into many events
        // burns the same junior capital as one aggregate loss (within one
        // share), instead of one extra share per event.
        let credit = self.overburned_loss_value.min(loss_value);
        self.overburned_loss_value -= credit;
        let uncovered = loss_value - credit;
        let burn = if uncovered == 0 || funded_value_before == 0 {
            0
        } else {
            let proportional = u64::try_from(mul_div_ceil_u128(
                uncovered,
                *total_reserve_shares as u128,
                funded_value_before,
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?;
            if proportional <= self.junior_reserve_shares {
                let burned_value =
                    mul_div_u128(proportional as u128, funded_value_before, *total_reserve_shares as u128)?;
                self.overburned_loss_value = self
                    .overburned_loss_value
                    .checked_add(burned_value.saturating_sub(uncovered))
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
            self.junior_reserve_shares.min(proportional)
        };
        self.junior_reserve_shares -= burn;
        *total_reserve_shares -= burn;
        if self.junior_reserve_shares == 0 {
            self.overburned_loss_value = 0;
        }
        Ok(TrancheLoss {
            reserve_shares_burned: burn,
            junior_value_before,
            senior_loss_value: loss_value.saturating_sub(junior_value_before),
            junior_wiped: self.junior_reserve_shares == 0 && self.junior_receipt_supply > 0,
        })
    }

    /// A generation may be archived while it still holds reserve shares once
    /// it is hollow: backing per receipt at most 0.1% of its opening value, or
    /// a receipt price, measured against its opening, at which the whole pool
    /// could no longer enter without passing the `u64` receipt supply. A
    /// seed-padded opening starts at `unit / opening_backing` receipts per
    /// share, which alone is no loss (Nemesis N120R2-HLP-01). Partial losses
    /// only raise the receipt price, so without this a generation that never
    /// wipes completely could end up unable to take new capital (Nemesis
    /// N5-REV-01). A wiped generation always qualifies.
    pub fn archivable(&self, total_reserve_shares: u64) -> Result<bool> {
        let backing = u128::from(self.junior_reserve_shares);
        let receipts = u128::from(self.junior_receipt_supply);
        if receipts == 0 {
            return Ok(false);
        }
        let unit = u128::from(JUNIOR_MIN_PERMANENT_RECEIPTS);
        let opening_backing = unit
            .checked_sub(u128::from(self.opening_receipt_padding))
            .ok_or(ErrorCode::BrokenInvariant)?;
        // Entering every senior share would bring the supply to
        // `receipts × total / backing`, here in opening units.
        let entering_all = mul_div_ceil_u128(receipts * u128::from(total_reserve_shares), opening_backing, unit)?;
        Ok(backing * unit * 1_000 <= receipts * opening_backing || entering_all > u128::from(u64::MAX) * backing)
    }

    /// Archive income indexes and bind the next mint before calling this.
    /// Outstanding old receipts retain no claim on new funded capital.
    pub fn retire_wiped_generation(&mut self) -> Result<Self> {
        // The caller redeems any archivable residual first.
        require!(
            self.junior_reserve_shares == 0 && self.junior_receipt_supply > 0,
            ErrorCode::InvalidArgument
        );
        let next = self.generation.checked_add(1).ok_or(ErrorCode::MarketMathOverflow)?;
        let retired = *self;
        *self = Self {
            generation: next,
            ..Self::default()
        };
        Ok(retired)
    }
}

#[cfg(test)]
mod tests {
    include!("../../tests/transitions/tranches/tranche_capital.rs");
}
