use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::revenue -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn revenue() {
    let mut v = Vectors::new("revenue");
    for _ in 0..3_000 * v.scale {
        let (amount, bps, carry) = (v.small(64), v.rng.gen_range(0..=10_000), v.rng.gen_range(0..10_000));
        vector!(v, "bps_share", [amount, u64::from(bps), u64::from(carry)], {
            let mut remainder = carry;
            (carry_bps_share(amount, bps, &mut remainder), remainder)
        } => (share, remainder) => [u64::from(remainder), share]);

        let (sold, payment, daily, last) = (v.int(90), v.int(90), v.small(64), v.small(40));
        let state = ProtocolAuctionState {
            accepted_mint: Pubkey::new_from_array([1; 32]),
            virtual_sold_reserve: sold,
            virtual_payment_reserve: payment,
            sold_rate_per_day: daily,
            last_update_slot: last,
            stream_remainder: v.rng.gen_range(0..432_010),
            staking_remainder_bps: carry,
        };
        let current = (last + v.small(26)).saturating_sub(v.small(2));
        let (free, near) = (v.small(64), v.near(sold / 10, 2.0).min(u64::MAX.into()) as u64);
        for amount in [free, near] {
            let input = [
                sold,
                payment,
                daily.into(),
                last.into(),
                state.stream_remainder.into(),
                carry.into(),
                amount.into(),
                current.into(),
                bps.into(),
            ];
            v.line("auction", &input, || {
                let quote = quote_protocol_auction_settlement(state, amount, current, bps)?;
                let next = quote.next_state;
                Ok([
                    quote.payment_amount.into(),
                    quote.staking_vault_amount.into(),
                    quote.treasury_amount.into(),
                    next.virtual_sold_reserve,
                    next.virtual_payment_reserve,
                    next.stream_remainder.into(),
                    next.staking_remainder_bps.into(),
                ]
                .map(|n: u128| n.to_string())
                .to_vec())
            });
        }
        referral(&mut v);
        borrow_limit(&mut v);
    }
}

/// A partner's share of the protocol's interest, and the debt shares that earn it.
fn referral(v: &mut Vectors) {
    use crate::state::{ReferralCommissionCarry, ReferralDebtBasis, ReferralInterestQuote};
    let (share, revenue, earned) = (v.rng.gen_range(0..=10_001_u16), v.small(64), v.int(128));
    let near = v.near(u128::from(revenue) << 64, 2.0);
    let carry = ReferralCommissionCarry {
        whole_atoms: v.pick(&[0, 0, 1]) * v.int(70),
        fractional_units: v.int(78) % (10_000 << 64),
    };
    let earned = v.pick(&[earned, near, near]);
    let (atoms, units) = (carry.whole_atoms, carry.fractional_units);
    vector!(v, "referral", [u128::from(revenue), u128::from(share), earned, atoms, units], {
        let mut carry = carry;
        (ReferralInterestQuote::with_protocol_revenue_and_carry(revenue, revenue, share, earned, &mut carry)?, carry)
    } => (quote, carry) => [quote.referral_amount, carry.whole_atoms, carry.fractional_units]);

    let (held, added, index) = (v.pick(&[0, 1, 1, 1]) * v.int(60), v.int(60), v.int(66));
    let basis = ReferralDebtBasis {
        index_q64: v.near(index, 1.0),
        extra: if held == 0 { 0 } else { v.int(60) % held },
    };
    vector!(v, "referral_issue", [held, added, index, basis.index_q64, basis.extra], {
        let mut basis = basis;
        basis.issue(held, added, index)?;
        basis
    } => next => [next.index_q64, next.extra]);
    let free = v.int(60).min(held);
    let burned = v.pick(&[held, held / 3, free]);
    vector!(v, "referral_realize", [burned, index, basis.index_q64, basis.extra], {
        let mut basis = basis;
        (basis.realize(burned, index)?, basis)
    } => (earned, next) => [earned, next.index_q64, next.extra]);
}

/// The daily limit on public borrowing.
fn borrow_limit(v: &mut Vectors) {
    use crate::state::DailyBorrowBucket;
    let (limit, last) = (v.small(64), v.small(40));
    let bucket = DailyBorrowBucket {
        borrowed_bucket: v.pick(&[0, 1, 1, 1, 1]) * v.near(limit.into(), 1.0).min(u64::MAX.into()) as u64,
        decay_remainder_ms: v.rng.gen_range(0..86_400_000),
        last_decay_slot: last,
    };
    let bits = v.pick(&[0, 12, 19, 26]);
    let slots = v.small(bits);
    let fields = [bucket.borrowed_bucket, bucket.decay_remainder_ms, limit, slots];
    let now = last + slots;
    vector!(v, "limit_drain", [fields[0], fields[1], fields[2], fields[3]], {
        let mut bucket = bucket;
        bucket.decay_to_slot(limit, now, crate::constants::MS_PER_DAY)?;
        bucket
    } => next => [next.borrowed_bucket, next.decay_remainder_ms]);
    let left = bucket.remaining(limit, now, crate::constants::MS_PER_DAY).unwrap();
    vector!(v, "limit_left", [fields[0], fields[1], fields[2], fields[3]],
        bucket.remaining(limit, now, crate::constants::MS_PER_DAY)? => out => [out]);
    for amount in [
        v.small(64),
        v.near(left.into(), 0.2) as u64,
        left,
        left.saturating_add(1),
    ] {
        vector!(v, "limit_borrow", [fields[0], fields[1], fields[2], fields[3], amount], {
            let mut bucket = bucket;
            bucket.record_borrow(amount, limit, now, crate::constants::MS_PER_DAY)?;
            bucket
        } => next => [next.borrowed_bucket, next.decay_remainder_ms]);
        vector!(v, "limit_repay", [fields[0], fields[1], amount], {
            let mut bucket = bucket;
            bucket.record_repayment(amount);
            bucket
        } => next => [next.borrowed_bucket, next.decay_remainder_ms]);
    }
}
