use super::*;

fn partner(interest_share_bps: u16, active: bool) -> ReferralPartner {
    ReferralPartner {
        authority: Pubkey::new_unique(),
        recipient: Pubkey::new_unique(),
        interest_share_bps,
        active,
        bump: 1,
    }
}

#[test]
fn referral_share_is_taken_only_from_protocol_interest_revenue() {
    let quote = ReferralInterestQuote::with_protocol_revenue(100_000, 19_800, Some(2_500)).unwrap();
    assert_eq!(quote.protocol_interest_revenue, 19_800);
    assert_eq!(quote.referral_amount, 4_950);
}

#[test]
fn protocol_share_cannot_exceed_the_payment() {
    assert!(ReferralInterestQuote::with_protocol_revenue(100, 101, Some(2_500)).is_err());
}

#[test]
fn runtime_cap_is_snapshotted_when_referral_is_bound() {
    let partner = partner(7_500, true);
    let bound_share_bps = partner.binding_interest_share_bps(4_000).unwrap();
    let quote = ReferralInterestQuote::with_protocol_revenue(100_000, 20_000, Some(bound_share_bps)).unwrap();
    assert_eq!(quote.interest_share_bps, 4_000);
    assert_eq!(quote.referral_amount, 8_000);
}

#[test]
fn inactive_partner_cannot_be_bound() {
    let partner = partner(5_000, false);
    assert_eq!(
        partner.binding_interest_share_bps(10_000).unwrap_err(),
        error!(ErrorCode::ReferralPartnerNotActive)
    );
}

#[test]
fn bound_share_survives_partner_deactivation_and_rate_changes() {
    let mut partner = partner(5_000, true);
    let bound_share_bps = partner.binding_interest_share_bps(10_000).unwrap();
    partner.configure(partner.authority, 1_000, false).unwrap();

    let quote = ReferralInterestQuote::with_protocol_revenue(100_000, 20_000, Some(bound_share_bps)).unwrap();
    assert_eq!(quote.interest_share_bps, 5_000);
    assert_eq!(quote.referral_amount, 10_000);
}

#[test]
fn tiny_payments_round_down() {
    let quote = ReferralInterestQuote::with_protocol_revenue(1, 0, Some(5_000)).unwrap();
    assert_eq!(quote.protocol_interest_revenue, 0);
    assert_eq!(quote.referral_amount, 0);
}

#[test]
fn split_repayments_keep_the_fractional_referral_share() {
    // A 10,000 bps markup gives the protocol half of every interest atom. At a
    // 50% referral share, one four-atom payment owes the partner one atom;
    // two two-atom payments must owe the same.
    let mut carry = 0;
    let first = ReferralInterestQuote::with_protocol_revenue_and_carry(2, 1, 5_000, 10_000, &mut carry).unwrap();
    let second = ReferralInterestQuote::with_protocol_revenue_and_carry(2, 1, 5_000, 10_000, &mut carry).unwrap();
    assert_eq!(first.referral_amount + second.referral_amount, 1);
    assert_eq!(carry, 0);
    // The share never exceeds the payment's own protocol revenue.
    let mut carry = 9_999;
    let zero = ReferralInterestQuote::with_protocol_revenue_and_carry(0, 0, 5_000, 10_000, &mut carry).unwrap();
    assert_eq!(zero.referral_amount, 0);
    assert_eq!(carry, 9_999);
}

#[test]
fn a_referral_cannot_claim_protocol_revenue_deferred_from_unreferred_debt() {
    // The shared ledger holds 2N interest atoms with N protocol atoms. Paying
    // the N unreferred one-atom debts first books zero protocol revenue each,
    // so each of the N referred one-atom payments books a whole protocol atom.
    let n = 4;
    let mut carry = 0;
    let mut referral = 0;
    for _ in 0..n {
        referral += ReferralInterestQuote::with_protocol_revenue_and_carry(1, 1, 10_000, 10_000, &mut carry)
            .unwrap()
            .referral_amount;
    }
    // Basing the share on the booked atom would pay the partner all N protocol
    // atoms, including the unreferred half. Each referred payment owns half.
    assert_eq!(referral, n / 2);
}
