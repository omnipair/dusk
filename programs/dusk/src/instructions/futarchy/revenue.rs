use anchor_lang::prelude::*;

use crate::{
    constants::{BPS_DENOMINATOR, FUTARCHY_AUTHORITY_SEED_PREFIX, MAX_REFERRAL_INTEREST_SHARE_BPS},
    errors::ErrorCode,
    events::{ProtocolAuctionRecipientsUpdated, ProtocolAuctionSplitUpdated, ReferralInterestShareCapUpdated},
    state::{FutarchyAuthority, ProtocolAuctionLane, ProtocolAuctionSplit},
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct UpdateProtocolRevenueArgs {
    pub swap_bps: Option<u16>,
    pub interest_bps: Option<u16>,
    pub max_referral_interest_share_bps: Option<u16>,
    pub protocol_auction_split: Option<ProtocolAuctionSplit>,
}

#[event_cpi]
#[derive(Accounts)]
pub struct UpdateProtocolRevenue<'info> {
    #[account(
        mut,
        address = futarchy_authority.authority @ ErrorCode::InvalidFutarchyAuthority
    )]
    pub authority_signer: Signer<'info>,

    #[account(
        mut,
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
}

impl<'info> UpdateProtocolRevenue<'info> {
    pub fn handle_update(ctx: Context<Self>, args: UpdateProtocolRevenueArgs) -> Result<()> {
        let UpdateProtocolRevenue {
            authority_signer,
            futarchy_authority,
            ..
        } = ctx.accounts;

        if let Some(swap_bps) = args.swap_bps {
            require_gte!(BPS_DENOMINATOR, swap_bps, ErrorCode::InvalidSwapFeeBps);
            futarchy_authority.revenue_share.swap_bps = swap_bps;
        }
        if let Some(interest_bps) = args.interest_bps {
            require_gte!(BPS_DENOMINATOR, interest_bps, ErrorCode::InvalidInterestFeeBps);
            futarchy_authority.revenue_share.interest_bps = interest_bps;
        }

        if let Some(max_referral_interest_share_bps) = args.max_referral_interest_share_bps {
            require_gte!(
                MAX_REFERRAL_INTEREST_SHARE_BPS,
                max_referral_interest_share_bps,
                ErrorCode::InvalidReferralInterestShareBps
            );
            futarchy_authority.max_referral_interest_share_bps = max_referral_interest_share_bps;
            emit_cpi!(ReferralInterestShareCapUpdated {
                authority: futarchy_authority.key(),
                max_referral_interest_share_bps,
                signer: authority_signer.key(),
            });
        }

        if let Some(protocol_auction_split) = args.protocol_auction_split {
            require!(protocol_auction_split.is_valid(), ErrorCode::InvalidDistribution);
            futarchy_authority.protocol_auction_split = protocol_auction_split;
            emit_cpi!(ProtocolAuctionSplitUpdated {
                authority: futarchy_authority.key(),
                fee_auction_bps: protocol_auction_split.fee_auction_bps,
                buyback_auction_bps: protocol_auction_split.buyback_auction_bps,
                signer: authority_signer.key(),
            });
        }

        Ok(())
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct UpdateRevenueRecipientsArgs {
    /// Also the fee auction lane's treasury.
    pub futarchy_treasury: Option<Pubkey>,
    /// Also the buyback auction lane's treasury.
    pub buybacks_vault: Option<Pubkey>,
    pub team_treasury: Option<Pubkey>,
}

#[event_cpi]
#[derive(Accounts)]
pub struct UpdateRevenueRecipients<'info> {
    #[account(
        mut,
        address = futarchy_authority.authority @ ErrorCode::InvalidFutarchyAuthority
    )]
    pub authority_signer: Signer<'info>,

    #[account(
        mut,
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
}

impl<'info> UpdateRevenueRecipients<'info> {
    pub fn handle_update(ctx: Context<Self>, args: UpdateRevenueRecipientsArgs) -> Result<()> {
        let UpdateRevenueRecipients {
            authority_signer,
            futarchy_authority,
            ..
        } = ctx.accounts;
        // The futarchy treasury and buybacks vault are the fee and buyback
        // lanes' treasuries, so a new wallet reroutes that lane (DUSK-101).
        let lane_wallets = [
            (ProtocolAuctionLane::Fee, args.futarchy_treasury),
            (ProtocolAuctionLane::Buyback, args.buybacks_vault),
        ];
        for (lane, wallet) in lane_wallets {
            if let Some(wallet) = wallet {
                futarchy_authority.set_lane_treasury(lane, wallet);
            }
        }
        if let Some(team_treasury) = args.team_treasury {
            futarchy_authority.recipients.team_treasury = team_treasury;
        }
        futarchy_authority.recipients.validate()?;

        for (lane, wallet) in lane_wallets {
            if wallet.is_none() {
                continue;
            }
            let recipients = futarchy_authority.auction_config(lane).recipients;
            emit_cpi!(ProtocolAuctionRecipientsUpdated {
                authority: futarchy_authority.key(),
                lane: lane.code(),
                treasury: recipients.treasury,
                staking_vault: recipients.staking_vault,
                treasury_bps: recipients.treasury_bps,
                staking_vault_bps: recipients.staking_vault_bps,
                signer: authority_signer.key(),
            });
        }

        Ok(())
    }
}
