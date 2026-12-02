use anchor_lang::prelude::*;

use crate::{
    constants::{BPS_DENOMINATOR, MAX_REFERRAL_INTEREST_SHARE_BPS},
    errors::ErrorCode,
};

/// The accrued protocol component of one position's debt shares. The extra
/// numerator units preserve earlier accrual exactly when new shares dilute it.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq, InitSpace)]
pub struct ReferralDebtBasis {
    pub index_q64: u128,
    pub extra: u128,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq, InitSpace)]
pub struct ReferralCommissionCarry {
    pub whole_atoms: u128,
    /// Sub-atom numerator with denominator 10,000 times 2^64.
    pub fractional_units: u128,
}

impl ReferralDebtBasis {
    pub(crate) fn issue(&mut self, held: u128, issued: u128, index: u128) -> Result<()> {
        if issued == 0 {
            return Ok(());
        }
        if held == 0 {
            self.index_q64 = index;
            self.extra = 0;
            return Ok(());
        }
        let outstanding = index
            .checked_sub(self.index_q64)
            .and_then(|v| v.checked_mul(held))
            .and_then(|v| v.checked_add(self.extra))
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let shares = held.checked_add(issued).ok_or(ErrorCode::DebtMathOverflow)?;
        self.index_q64 = index
            .checked_sub(outstanding / shares)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        self.extra = outstanding % shares;
        Ok(())
    }

    pub(crate) fn realize(&mut self, burned: u128, index: u128) -> Result<u128> {
        let extra = self.extra.min(burned);
        self.extra -= extra;
        index
            .checked_sub(self.index_q64)
            .and_then(|v| v.checked_mul(burned))
            .and_then(|v| v.checked_add(extra))
            .ok_or_else(|| ErrorCode::DebtMathOverflow.into())
    }
}

/// A permissioned, protocol-wide referral registry entry.
#[account]
#[derive(Debug, InitSpace)]
pub struct ReferralPartner {
    pub authority: Pubkey,
    pub recipient: Pubkey,
    pub interest_share_bps: u16,
    pub active: bool,
    pub bump: u8,
}

impl ReferralPartner {
    pub fn initialize(&mut self, authority: Pubkey, interest_share_bps: u16, active: bool, bump: u8) -> Result<()> {
        require_keys_neq!(authority, Pubkey::default(), ErrorCode::InvalidReferralPartner);
        validate_interest_share_bps(interest_share_bps)?;
        self.authority = authority;
        self.recipient = authority;
        self.interest_share_bps = interest_share_bps;
        self.active = active;
        self.bump = bump;
        Ok(())
    }

    pub fn configure(&mut self, authority: Pubkey, interest_share_bps: u16, active: bool) -> Result<()> {
        require_keys_eq!(self.authority, authority, ErrorCode::InvalidReferralPartner);
        validate_interest_share_bps(interest_share_bps)?;
        self.interest_share_bps = interest_share_bps;
        self.active = active;
        Ok(())
    }

    pub fn set_recipient(&mut self, authority: Pubkey, recipient: Pubkey) -> Result<()> {
        require_keys_eq!(self.authority, authority, ErrorCode::InvalidReferralPartner);
        require_keys_neq!(recipient, Pubkey::default(), ErrorCode::InvalidRecipient);
        self.recipient = recipient;
        Ok(())
    }

    pub fn binding_interest_share_bps(&self, runtime_cap_bps: u16) -> Result<u16> {
        validate_interest_share_bps(runtime_cap_bps)?;
        require!(self.active, ErrorCode::ReferralPartnerNotActive);
        Ok(self.interest_share_bps.min(runtime_cap_bps))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReferralInterestQuote {
    pub interest_paid: u64,
    pub protocol_interest_revenue: u64,
    pub interest_share_bps: u16,
    pub referral_amount: u64,
}

impl ReferralInterestQuote {
    /// The referral share comes only from the protocol share of this
    /// payment.
    pub(crate) fn with_protocol_revenue(
        interest_paid: u64,
        protocol_interest_revenue: u64,
        interest_share_bps: Option<u16>,
    ) -> Result<Self> {
        require_gte!(interest_paid, protocol_interest_revenue, ErrorCode::FeeMathOverflow);
        let Some(interest_share_bps) = interest_share_bps else {
            return Ok(Self {
                interest_paid,
                protocol_interest_revenue,
                ..Self::default()
            });
        };
        validate_interest_share_bps(interest_share_bps)?;
        let referral_amount = u64::try_from(
            u128::from(protocol_interest_revenue) * u128::from(interest_share_bps) / u128::from(BPS_DENOMINATOR),
        )
        .map_err(|_| ErrorCode::FeeMathOverflow)?;
        Ok(Self {
            interest_paid,
            protocol_interest_revenue,
            interest_share_bps,
            referral_amount,
        })
    }

    /// Charge the historical protocol earnings of the shares retired in this
    /// payment. Unfunded whole atoms and fractional atoms stay with the partner.
    pub(crate) fn with_protocol_revenue_and_carry(
        interest_paid: u64,
        protocol_interest_revenue: u64,
        interest_share_bps: u16,
        earned_protocol_q64: u128,
        pending: &mut ReferralCommissionCarry,
    ) -> Result<Self> {
        validate_interest_share_bps(interest_share_bps)?;
        require_gte!(interest_paid, protocol_interest_revenue, ErrorCode::FeeMathOverflow);
        let bps = u128::from(BPS_DENOMINATOR);
        let share = u128::from(interest_share_bps);
        let scale = bps << 64;
        // Split before multiplying: a full u64 token balance expressed in Q64
        // already occupies all 128 bits. Carry both whole unfunded atoms and
        // the exact sub-atom numerator across differently sized repayments.
        let whole_bps = (earned_protocol_q64 >> 64) * share;
        let fraction =
            ((whole_bps % bps) << 64) + u128::from(earned_protocol_q64 as u64) * share + pending.fractional_units;
        let earned = whole_bps / bps + fraction / scale;
        let available = pending
            .whole_atoms
            .checked_add(earned)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        let referral_amount = available.min(u128::from(protocol_interest_revenue)) as u64;
        pending.whole_atoms = available - u128::from(referral_amount);
        pending.fractional_units = fraction % scale;
        Ok(Self {
            interest_paid,
            protocol_interest_revenue,
            interest_share_bps,
            referral_amount,
        })
    }
}

fn validate_interest_share_bps(bps: u16) -> Result<()> {
    require_gte!(
        MAX_REFERRAL_INTEREST_SHARE_BPS,
        bps,
        ErrorCode::InvalidReferralInterestShareBps
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    include!("../tests/state/referral_partner.rs");
}
