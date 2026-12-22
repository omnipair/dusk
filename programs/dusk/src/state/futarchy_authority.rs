use anchor_lang::prelude::*;

use crate::{constants::*, errors::ErrorCode};

#[derive(Clone, Debug, Default, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub struct RevenueShare {
    pub swap_bps: u16,
    /// Global markup added to base borrowing interest. Each market closes
    /// elapsed interest at its previous value before binding a changed markup.
    pub interest_bps: u16,
}

impl RevenueShare {
    /// The protocol takes less than half of a swap's base fee
    /// (`MAX_PROTOCOL_SWAP_SHARE_BPS`). Every writer of `swap_bps` checks it.
    pub fn require_swap_share(swap_bps: u16) -> Result<()> {
        require_gte!(MAX_PROTOCOL_SWAP_SHARE_BPS, swap_bps, ErrorCode::InvalidSwapFeeBps);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub enum ProtocolAuctionLane {
    #[default]
    Fee,
    Buyback,
}

impl ProtocolAuctionLane {
    pub fn code(self) -> u8 {
        match self {
            Self::Fee => 0,
            Self::Buyback => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub enum ProtocolRevenueSource {
    #[default]
    Swap,
    Interest,
}

impl ProtocolRevenueSource {
    pub fn code(self) -> u8 {
        match self {
            Self::Swap => 0,
            Self::Interest => 1,
        }
    }
}

/// Protocol revenue wallets, as in v1. Each auction lane pays its wallet as
/// the lane treasury. Recipient token accounts are validated
/// against these owners.
#[derive(Clone, Debug, Default, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub struct RevenueRecipients {
    /// Treasury of the fee auction lane; also receives delegated leverage-close fees.
    pub futarchy_treasury: Pubkey,
    /// Treasury of the buyback auction lane.
    pub buybacks_vault: Pubkey,
    /// Receives the market creation fee.
    pub team_treasury: Pubkey,
}

impl RevenueRecipients {
    /// Fees land in token accounts these wallets own. The default key can
    /// never sign a token transfer, so fees sent to it would be locked for
    /// good.
    pub fn validate(&self) -> Result<()> {
        for owner in [self.futarchy_treasury, self.buybacks_vault, self.team_treasury] {
            require_keys_neq!(owner, Pubkey::default(), ErrorCode::InvalidRecipient);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub struct ProtocolAuctionSplit {
    pub fee_auction_bps: u16,
    pub buyback_auction_bps: u16,
}

impl Default for ProtocolAuctionSplit {
    fn default() -> Self {
        Self {
            fee_auction_bps: BPS_DENOMINATOR,
            buyback_auction_bps: 0,
        }
    }
}

impl ProtocolAuctionSplit {
    pub fn is_valid(&self) -> bool {
        self.fee_auction_bps.saturating_add(self.buyback_auction_bps) == BPS_DENOMINATOR
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub struct ProtocolAuctionParams {
    /// Initial virtual inventory in raw sold-token atoms, independent of custody.
    pub virtual_sold_reserve: u64,
    /// Initial virtual payment reserve in raw accepted-token atoms.
    pub virtual_payment_reserve: u64,
    /// Virtual sold-token atoms streamed per nominal protocol day. Zero stops
    /// streaming while preserving constant-product sales at the configured depth.
    pub sold_rate_per_day: u64,
}

impl ProtocolAuctionParams {
    pub fn validate(&self) -> Result<()> {
        require!(self.virtual_sold_reserve > 0, ErrorCode::InvalidAuctionConfig);
        require!(self.virtual_payment_reserve > 0, ErrorCode::InvalidAuctionConfig);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub struct ProtocolAuctionRecipients {
    pub treasury: Pubkey,
    pub staking_vault: Pubkey,
    pub treasury_bps: u16,
    pub staking_vault_bps: u16,
}

impl ProtocolAuctionRecipients {
    pub fn treasury_only(treasury: Pubkey, staking_vault: Pubkey) -> Self {
        Self {
            treasury,
            staking_vault,
            treasury_bps: BPS_DENOMINATOR,
            staking_vault_bps: 0,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.treasury_bps.saturating_add(self.staking_vault_bps) == BPS_DENOMINATOR
    }

    /// Owners with a nonzero share of each auction payment.
    pub fn paid_owners(&self) -> impl Iterator<Item = Pubkey> {
        [
            (self.treasury, self.treasury_bps),
            (self.staking_vault, self.staking_vault_bps),
        ]
        .into_iter()
        .filter(|(_, bps)| *bps > 0)
        .map(|(owner, _)| owner)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, InitSpace)]
pub struct ProtocolAuctionConfig {
    /// Default payment mint for newly configured curves. Each curve stores its
    /// own mint; changing this default never reinterprets existing reserves.
    pub accepted_mint: Pubkey,
    pub recipients: ProtocolAuctionRecipients,
}

impl ProtocolAuctionConfig {
    pub fn initialize(accepted_mint: Pubkey, treasury: Pubkey, staking_vault: Pubkey) -> Result<Self> {
        // Bootstrap must meet the same invariant later updates do, so a lane
        // is never stored with a default payment mint.
        let config = Self {
            accepted_mint,
            recipients: ProtocolAuctionRecipients::treasury_only(treasury, staking_vault),
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        require_keys_neq!(self.accepted_mint, Pubkey::default(), ErrorCode::InvalidMint);
        require!(self.recipients.is_valid(), ErrorCode::InvalidDistribution);
        // A paid recipient owning the default key could never move its
        // proceeds out of the token account they land in.
        for owner in self.recipients.paid_owners() {
            require_keys_neq!(owner, Pubkey::default(), ErrorCode::InvalidRecipient);
        }
        Ok(())
    }
}

#[account]
#[derive(Debug, InitSpace)]
pub struct FutarchyAuthority {
    pub version: u8,
    pub authority: Pubkey,
    pub recipients: RevenueRecipients,
    pub revenue_share: RevenueShare,
    pub max_referral_interest_share_bps: u16,
    pub protocol_auction_split: ProtocolAuctionSplit,
    pub fee_auction: ProtocolAuctionConfig,
    pub buyback_auction: ProtocolAuctionConfig,
    pub global_reduce_only: bool,
    pub bump: u8,
    /// Emergency keys: each may switch reduce-only and withdrawal pauses on,
    /// never off. Members first, unused slots the default key. The futarchy
    /// authority sets the whole list and switches guards off.
    pub guardians: Guardians,
    /// Share of a meter's floor that may leave a market per 24 hours.
    pub outflow_cap_bps: u16,
}

/// Guardian slots, members first and unused slots the default key.
#[derive(Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
#[cfg_attr(feature = "idl-build", derive(AnchorSerialize, AnchorDeserialize))]
pub struct Guardians {
    pub keys: [Pubkey; MAX_GUARDIANS as usize],
}

// One 160-byte read and write: the derived codec reads the keys one at a time,
// about 150 CU each, on every instruction that loads the futarchy authority,
// every swap included. The bytes are the derived layout the IDL publishes.
#[cfg(not(feature = "idl-build"))]
impl AnchorSerialize for Guardians {
    fn serialize<W: std::io::Write>(&self, writer: &mut W) -> std::io::Result<()> {
        let mut bytes = [0u8; Self::INIT_SPACE];
        for (index, key) in self.keys.iter().enumerate() {
            bytes[index * 32..(index + 1) * 32].copy_from_slice(key.as_ref());
        }
        writer.write_all(&bytes)
    }
}

#[cfg(not(feature = "idl-build"))]
impl AnchorDeserialize for Guardians {
    fn deserialize_reader<R: std::io::Read>(reader: &mut R) -> std::io::Result<Self> {
        let mut bytes = [0u8; Self::INIT_SPACE];
        reader.read_exact(&mut bytes)?;
        let mut guardians = Self::default();
        for (index, key) in guardians.keys.iter_mut().enumerate() {
            let slot: [u8; 32] = bytes[index * 32..(index + 1) * 32].try_into().expect("32-byte key");
            *key = Pubkey::new_from_array(slot);
        }
        Ok(guardians)
    }
}

impl FutarchyAuthority {
    /// Serialized account version. Pre-deployment feature iterations remain at
    /// version 1; increment only for an incompatible post-deployment layout.
    pub const CURRENT_VERSION: u8 = 1;

    pub fn validate(&self) -> Result<()> {
        require_eq!(self.version, Self::CURRENT_VERSION, ErrorCode::InvalidVersion);
        RevenueShare::require_swap_share(self.revenue_share.swap_bps)?;
        self.validate_referral_interest_share_cap()?;
        require!(self.protocol_auction_split.is_valid(), ErrorCode::InvalidDistribution);
        self.recipients.validate()?;
        Self::require_guardian_list(&self.guardians)?;
        require!(
            (1..=BPS_DENOMINATOR).contains(&self.outflow_cap_bps),
            ErrorCode::InvalidOutflowCap
        );
        self.fee_auction.validate()?;
        self.buyback_auction.validate()?;
        // One payout configuration: each lane's treasury is its revenue
        // wallet.
        for (lane, wallet) in [
            (ProtocolAuctionLane::Fee, self.recipients.futarchy_treasury),
            (ProtocolAuctionLane::Buyback, self.recipients.buybacks_vault),
        ] {
            require_keys_eq!(
                self.auction_config(lane).recipients.treasury,
                wallet,
                ErrorCode::InvalidRecipient
            );
        }
        Ok(())
    }

    pub fn validate_referral_interest_share_cap(&self) -> Result<()> {
        require_gte!(
            MAX_REFERRAL_INTEREST_SHARE_BPS,
            self.max_referral_interest_share_bps,
            ErrorCode::InvalidReferralInterestShareBps
        );
        Ok(())
    }

    /// Packs 1 to `MAX_GUARDIANS` distinct, non-default keys into the slots.
    pub fn guardian_slots(guardians: &[Pubkey]) -> Result<Guardians> {
        require!(
            (1..=MAX_GUARDIANS as usize).contains(&guardians.len()),
            ErrorCode::InvalidGuardianList
        );
        // The default key marks an unused slot, so it is never a member.
        require!(!guardians.contains(&Pubkey::default()), ErrorCode::InvalidGuardianList);
        let mut slots = Guardians::default();
        slots.keys[..guardians.len()].copy_from_slice(guardians);
        Self::require_guardian_list(&slots)?;
        Ok(slots)
    }

    /// At least one member, members distinct and first, the rest default.
    fn require_guardian_list(slots: &Guardians) -> Result<()> {
        let slots = &slots.keys;
        let members = slots.iter().take_while(|key| **key != Pubkey::default()).count();
        require!(members > 0, ErrorCode::InvalidGuardianList);
        require!(
            slots[members..].iter().all(|key| *key == Pubkey::default()),
            ErrorCode::InvalidGuardianList
        );
        for (index, key) in slots[..members].iter().enumerate() {
            require!(!slots[..index].contains(key), ErrorCode::InvalidGuardianList);
        }
        Ok(())
    }

    /// Whether `signer` is one of the listed guardians.
    pub fn is_guardian(&self, signer: Pubkey) -> bool {
        signer != Pubkey::default() && self.guardians.keys.contains(&signer)
    }

    pub fn is_reduce_only(&self, market_reduce_only: bool) -> bool {
        self.global_reduce_only || market_reduce_only
    }

    #[allow(clippy::too_many_arguments)]
    pub fn initialize(
        authority: Pubkey,
        swap_bps: Option<u16>,
        interest_bps: Option<u16>,
        max_referral_interest_share_bps: u16,
        futarchy_treasury: Pubkey,
        buybacks_vault: Pubkey,
        team_treasury: Pubkey,
        staking_vault: Pubkey,
        fee_auction_accepted_mint: Pubkey,
        buyback_auction_accepted_mint: Pubkey,
        bump: u8,
        first_guardian: Pubkey,
    ) -> Result<Self> {
        let swap_bps = swap_bps.unwrap_or(DEFAULT_PROTOCOL_REVENUE_SHARE_BPS);
        let interest_bps = interest_bps.unwrap_or(DEFAULT_PROTOCOL_REVENUE_SHARE_BPS);
        RevenueShare::require_swap_share(swap_bps)?;
        require_gte!(BPS_DENOMINATOR, interest_bps, ErrorCode::InvalidInterestFeeBps);
        require_gte!(
            MAX_REFERRAL_INTEREST_SHARE_BPS,
            max_referral_interest_share_bps,
            ErrorCode::InvalidReferralInterestShareBps
        );

        let recipients = RevenueRecipients {
            futarchy_treasury,
            buybacks_vault,
            team_treasury,
        };
        recipients.validate()?;

        Ok(Self {
            version: Self::CURRENT_VERSION,
            authority,
            recipients,
            revenue_share: RevenueShare { swap_bps, interest_bps },
            max_referral_interest_share_bps,
            protocol_auction_split: ProtocolAuctionSplit::default(),
            fee_auction: ProtocolAuctionConfig::initialize(
                fee_auction_accepted_mint,
                futarchy_treasury,
                staking_vault,
            )?,
            buyback_auction: ProtocolAuctionConfig::initialize(
                buyback_auction_accepted_mint,
                buybacks_vault,
                staking_vault,
            )?,
            global_reduce_only: false,
            bump,
            guardians: Self::guardian_slots(&[first_guardian])?,
            outflow_cap_bps: crate::state::DEFAULT_OUTFLOW_CAP_BPS,
        })
    }

    pub fn auction_config(&self, lane: ProtocolAuctionLane) -> &ProtocolAuctionConfig {
        match lane {
            ProtocolAuctionLane::Fee => &self.fee_auction,
            ProtocolAuctionLane::Buyback => &self.buyback_auction,
        }
    }

    pub fn auction_config_mut(&mut self, lane: ProtocolAuctionLane) -> &mut ProtocolAuctionConfig {
        match lane {
            ProtocolAuctionLane::Fee => &mut self.fee_auction,
            ProtocolAuctionLane::Buyback => &mut self.buyback_auction,
        }
    }

    /// Route a lane's auction proceeds as v1 routed fees: the fee lane pays
    /// the futarchy treasury and the buyback lane the buybacks vault. The
    /// wallet and the lane treasury are set together, so they never disagree.
    pub fn set_lane_treasury(&mut self, lane: ProtocolAuctionLane, treasury: Pubkey) {
        match lane {
            ProtocolAuctionLane::Fee => self.recipients.futarchy_treasury = treasury,
            ProtocolAuctionLane::Buyback => self.recipients.buybacks_vault = treasury,
        }
        self.auction_config_mut(lane).recipients.treasury = treasury;
    }
}

#[macro_export]
macro_rules! generate_futarchy_authority_seeds {
    ($futarchy_authority:expr) => {
        [FUTARCHY_AUTHORITY_SEED_PREFIX, &[$futarchy_authority.bump]]
    };
}

#[cfg(test)]
mod tests {
    include!("../tests/state/futarchy_authority.rs");
}
