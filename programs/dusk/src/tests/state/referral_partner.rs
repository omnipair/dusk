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
    let mut carry = ReferralCommissionCarry::default();
    let first = ReferralInterestQuote::with_protocol_revenue_and_carry(2, 1, 5_000, crate::constants::YIELD_GROWTH_SCALE_Q64, &mut carry).unwrap();
    let second = ReferralInterestQuote::with_protocol_revenue_and_carry(2, 1, 5_000, crate::constants::YIELD_GROWTH_SCALE_Q64, &mut carry).unwrap();
    assert_eq!(first.referral_amount + second.referral_amount, 1);
    assert_eq!(carry, ReferralCommissionCarry::default());
    // The share never exceeds the payment's own protocol revenue.
    let mut carry = ReferralCommissionCarry { fractional_units: 9_999, ..Default::default() };
    let zero = ReferralInterestQuote::with_protocol_revenue_and_carry(0, 0, 5_000, 0, &mut carry).unwrap();
    assert_eq!(zero.referral_amount, 0);
    assert_eq!(carry.fractional_units, 9_999);
}

#[test]
fn a_referral_cannot_claim_protocol_revenue_deferred_from_unreferred_debt() {
    // The shared ledger holds 2N interest atoms with N protocol atoms. Paying
    // the N unreferred one-atom debts first books zero protocol revenue each,
    // so each of the N referred one-atom payments books a whole protocol atom.
    let n = 4;
    let mut carry = ReferralCommissionCarry::default();
    let mut referral = 0;
    for _ in 0..n {
        referral += ReferralInterestQuote::with_protocol_revenue_and_carry(1, 1, 10_000, crate::constants::YIELD_GROWTH_SCALE_Q64 / 2, &mut carry)
            .unwrap()
            .referral_amount;
    }
    // Basing the share on the booked atom would pay the partner all N protocol
    // atoms, including the unreferred half. Each referred payment owns half.
    assert_eq!(referral, n / 2);
}

#[test]
fn historical_markup_and_unfunded_whole_atoms_survive_repayment() {
    let scale = crate::constants::YIELD_GROWTH_SCALE_Q64;
    let mut basis = ReferralDebtBasis::default();
    basis.issue(0, 4, 0).unwrap();
    basis.issue(4, 4, scale).unwrap();
    let first = basis.realize(4, scale).unwrap();
    let second = basis.realize(4, scale).unwrap();
    assert_eq!(first + second, 4 * scale);
    let mut pending = ReferralCommissionCarry::default();
    let unfunded = ReferralInterestQuote::with_protocol_revenue_and_carry(4, 0, 5_000, first, &mut pending).unwrap();
    assert_eq!(unfunded.referral_amount, 0);
    let paid = ReferralInterestQuote::with_protocol_revenue_and_carry(4, 2, 5_000, second, &mut pending).unwrap();
    assert_eq!((paid.referral_amount, pending), (2, ReferralCommissionCarry::default()));
}

#[test]
fn full_width_referral_earnings_and_sub_index_markup_stay_payable() {
    let mut pending = ReferralCommissionCarry::default();
    let paid = ReferralInterestQuote::with_protocol_revenue_and_carry(
        u64::MAX, u64::MAX, 10_000, u128::MAX, &mut pending,
    ).unwrap();
    assert_eq!(paid.referral_amount, u64::MAX);
    assert_eq!(pending.whole_atoms, 0);
    assert_eq!(pending.fractional_units, u128::from(u64::MAX) * 10_000);
    let mut basis = ReferralDebtBasis::default();
    basis.issue(0, 10_000_000_000, 0).unwrap();
    let earned = basis.realize(10_000_000_000, crate::constants::YIELD_GROWTH_SCALE_Q64 / 2_000_000_000).unwrap();
    assert_eq!(earned >> 64, 4);
}
