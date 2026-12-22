use super::*;

    #[test]
    fn protocol_share_defaults_preserve_explicit_overrides_and_validate_bounds() {
        let initialize = |swap_bps, interest_bps| {
            FutarchyAuthority::initialize(
                Pubkey::new_unique(),
                swap_bps,
                interest_bps,
                0,
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                1,
                Pubkey::new_unique(),
            )
        };
        for (swap, interest, expected_swap, expected_interest) in [
            (None, None, 2_000, 2_000),
            (Some(0), None, 0, 2_000),
            (None, Some(0), 2_000, 0),
            (Some(125), Some(250), 125, 250),
            (Some(MAX_PROTOCOL_SWAP_SHARE_BPS), Some(BPS_DENOMINATOR), MAX_PROTOCOL_SWAP_SHARE_BPS, BPS_DENOMINATOR),
        ] {
            let authority = initialize(swap, interest).unwrap();
            assert_eq!(authority.revenue_share.swap_bps, expected_swap);
            assert_eq!(authority.revenue_share.interest_bps, expected_interest);
        }
        for swap_bps in [MAX_PROTOCOL_SWAP_SHARE_BPS + 1, 5_000, 7_500, BPS_DENOMINATOR, BPS_DENOMINATOR + 1] {
            assert_eq!(initialize(Some(swap_bps), None).unwrap_err(), error!(ErrorCode::InvalidSwapFeeBps));
        }
        assert_eq!(
            initialize(None, Some(BPS_DENOMINATOR + 1)).unwrap_err(),
            error!(ErrorCode::InvalidInterestFeeBps)
        );
    }

    #[test]
    fn default_auction_split_routes_all_protocol_revenue_to_fee_lane() {
        let split = ProtocolAuctionSplit::default();

        assert_eq!(split.fee_auction_bps, BPS_DENOMINATOR);
        assert_eq!(split.buyback_auction_bps, 0);
        assert!(split.is_valid());
    }

    #[test]
    fn auction_params_require_positive_reserves_and_allow_zero_streaming() {
        let mut params = ProtocolAuctionParams {
            virtual_sold_reserve: 100,
            virtual_payment_reserve: 200,
            sold_rate_per_day: 0,
        };
        params.validate().unwrap();
        params.virtual_sold_reserve = 0;
        assert_eq!(params.validate().unwrap_err(), error!(ErrorCode::InvalidAuctionConfig));
        params.virtual_sold_reserve = 100;
        params.virtual_payment_reserve = 0;
        assert_eq!(params.validate().unwrap_err(), error!(ErrorCode::InvalidAuctionConfig));
    }

    #[test]
    fn initialized_authority_uses_treasury_only_auction_recipients() {
        let authority = Pubkey::new_unique();
        let treasury = Pubkey::new_unique();
        let buybacks_vault = Pubkey::new_unique();
        let team_treasury = Pubkey::new_unique();
        let staking_vault = Pubkey::new_unique();
        let fee_accepted_mint = Pubkey::new_unique();
        let buyback_accepted_mint = Pubkey::new_unique();

        let mut futarchy = FutarchyAuthority::initialize(
            authority,
            None,
            None,
            2_500,
            treasury,
            buybacks_vault,
            team_treasury,
            staking_vault,
            fee_accepted_mint,
            buyback_accepted_mint,
            42,
            Pubkey::new_unique(),
        )
        .unwrap();

        assert_eq!(futarchy.revenue_share.swap_bps, DEFAULT_PROTOCOL_REVENUE_SHARE_BPS);
        assert_eq!(futarchy.revenue_share.interest_bps, DEFAULT_PROTOCOL_REVENUE_SHARE_BPS);
        assert_eq!(futarchy.fee_auction.accepted_mint, fee_accepted_mint);
        assert_eq!(futarchy.version, FutarchyAuthority::CURRENT_VERSION);
        assert_eq!(futarchy.max_referral_interest_share_bps, 2_500);
        assert_eq!(
            futarchy.buyback_auction.accepted_mint,
            buyback_accepted_mint
        );
        assert_eq!(futarchy.fee_auction.recipients.treasury, treasury);
        assert_eq!(futarchy.fee_auction.recipients.staking_vault, staking_vault);
        assert_eq!(
            futarchy.fee_auction.recipients.treasury_bps,
            BPS_DENOMINATOR
        );
        assert_eq!(futarchy.fee_auction.recipients.staking_vault_bps, 0);
        // The buyback lane pays the buybacks vault, not the treasury.
        assert_eq!(futarchy.buyback_auction.recipients.treasury, buybacks_vault);
        assert_eq!(futarchy.buyback_auction.recipients.staking_vault, staking_vault);
        assert_eq!(futarchy.recipients.team_treasury, team_treasury);
        futarchy.validate().unwrap();

        futarchy.max_referral_interest_share_bps = 0;
        futarchy.validate().unwrap();
        futarchy.max_referral_interest_share_bps = BPS_DENOMINATOR;
        futarchy.validate().unwrap();
        futarchy.max_referral_interest_share_bps = BPS_DENOMINATOR + 1;
        assert_eq!(
            futarchy.validate().unwrap_err(),
            error!(ErrorCode::InvalidReferralInterestShareBps)
        );
    }

#[test]
fn auction_lane_bootstrap_rejects_a_default_payment_mint() {
    let treasury = Pubkey::new_unique();
    assert!(ProtocolAuctionConfig::initialize(Pubkey::default(), treasury, Pubkey::default()).is_err());
    assert!(ProtocolAuctionConfig::initialize(Pubkey::new_unique(), treasury, Pubkey::default()).is_ok());
}

/// Each auction lane pays its v1 revenue wallet, and every path that
/// changes one changes the other. A lane treasury that drifts from its wallet
/// fails validation, so settlement cannot pay it.
#[test]
fn lane_treasuries_follow_their_revenue_wallets() {
    let key = Pubkey::new_unique;
    let (treasury, buybacks_vault) = (key(), key());
    let mut futarchy =
        FutarchyAuthority::initialize(key(), None, None, 0, treasury, buybacks_vault, key(), key(), key(), key(), 1, Pubkey::new_unique())
            .unwrap();
    let lanes = |futarchy: &FutarchyAuthority| {
        [
            (futarchy.recipients.futarchy_treasury, futarchy.fee_auction.recipients.treasury),
            (futarchy.recipients.buybacks_vault, futarchy.buyback_auction.recipients.treasury),
        ]
    };
    assert_eq!(lanes(&futarchy), [(treasury, treasury), (buybacks_vault, buybacks_vault)]);

    let new_treasury = key();
    futarchy.set_lane_treasury(ProtocolAuctionLane::Fee, new_treasury);
    assert_eq!(lanes(&futarchy), [(new_treasury, new_treasury), (buybacks_vault, buybacks_vault)]);
    futarchy.validate().unwrap();

    let new_vault = key();
    futarchy.set_lane_treasury(ProtocolAuctionLane::Buyback, new_vault);
    assert_eq!(lanes(&futarchy), [(new_treasury, new_treasury), (new_vault, new_vault)]);
    futarchy.validate().unwrap();

    for lane in [ProtocolAuctionLane::Fee, ProtocolAuctionLane::Buyback] {
        let mut drifted = futarchy.clone();
        drifted.auction_config_mut(lane).recipients.treasury = key();
        assert_eq!(drifted.validate().unwrap_err(), error!(ErrorCode::InvalidRecipient));
    }
    let mut drifted = futarchy.clone();
    drifted.recipients.buybacks_vault = key();
    assert_eq!(drifted.validate().unwrap_err(), error!(ErrorCode::InvalidRecipient));
}

/// Settlement refuses a bidder among the paid owners; a recipient
/// without a share is not paid and may bid.
#[test]
fn auction_paid_owners_skip_recipients_without_a_share() {
    let (treasury, staking_vault) = (Pubkey::new_unique(), Pubkey::new_unique());
    let mut recipients = ProtocolAuctionRecipients::treasury_only(treasury, staking_vault);
    assert_eq!(recipients.paid_owners().collect::<Vec<_>>(), vec![treasury]);
    recipients.treasury_bps = 7_000;
    recipients.staking_vault_bps = 3_000;
    assert_eq!(recipients.paid_owners().collect::<Vec<_>>(), vec![treasury, staking_vault]);
}

/// Fees sent to a token account the default key owns can never move
/// again, so every paid revenue recipient must be a real key.
#[test]
fn revenue_recipients_reject_the_default_key() {
    let key = Pubkey::new_unique;
    let initialize = |treasury, buybacks_vault, team_treasury| {
        FutarchyAuthority::initialize(
            key(),
            None,
            None,
            0,
            treasury,
            buybacks_vault,
            team_treasury,
            key(),
            key(),
            key(),
            1,
            Pubkey::new_unique(),
        )
    };
    for (treasury, buybacks_vault, team_treasury) in [
        (Pubkey::default(), key(), key()),
        (key(), Pubkey::default(), key()),
        (key(), key(), Pubkey::default()),
    ] {
        assert_eq!(
            initialize(treasury, buybacks_vault, team_treasury).unwrap_err(),
            error!(ErrorCode::InvalidRecipient)
        );
    }
    initialize(key(), key(), key()).unwrap();

    // An auction recipient with a share must be a real key; an unpaid one may
    // stay unset.
    let mut auction = ProtocolAuctionConfig::initialize(key(), key(), Pubkey::default()).unwrap();
    auction.recipients.treasury_bps = BPS_DENOMINATOR - 1;
    auction.recipients.staking_vault_bps = 1;
    assert_eq!(auction.validate().unwrap_err(), error!(ErrorCode::InvalidRecipient));
    auction.recipients.staking_vault = key();
    auction.validate().unwrap();
    auction.recipients.treasury = Pubkey::default();
    assert_eq!(auction.validate().unwrap_err(), error!(ErrorCode::InvalidRecipient));
}

/// The protocol's share of a swap's base fee stays below half: 4,999 bps is
/// accepted and 5,000 or more refused by the shared check every writer uses
/// (initialization, the governance setter, and `validate` on stored state),
/// and the default passes it.
#[test]
fn the_protocol_swap_share_stays_below_half() {
    assert_eq!(MAX_PROTOCOL_SWAP_SHARE_BPS, 4_999);
    RevenueShare::require_swap_share(DEFAULT_PROTOCOL_REVENUE_SHARE_BPS).unwrap();
    RevenueShare::require_swap_share(0).unwrap();
    RevenueShare::require_swap_share(4_999).unwrap();
    for swap_bps in [5_000, 5_001, 9_999, BPS_DENOMINATOR, u16::MAX] {
        assert_eq!(RevenueShare::require_swap_share(swap_bps).unwrap_err(), error!(ErrorCode::InvalidSwapFeeBps));
    }
    let key = Pubkey::new_unique;
    let mut authority =
        FutarchyAuthority::initialize(key(), Some(4_999), None, 0, key(), key(), key(), key(), key(), key(), 1, Pubkey::new_unique()).unwrap();
    authority.validate().unwrap();
    authority.revenue_share.swap_bps = 5_000;
    assert_eq!(authority.validate().unwrap_err(), error!(ErrorCode::InvalidSwapFeeBps));
}
