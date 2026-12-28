use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::ledger -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn ledger() {
    let mut v = Vectors::new("ledger");
    for _ in 0..3_000 * v.scale {
        let (amount, denominator, free, carry) = (v.small(64), v.small(64), v.small(64), v.small(64));
        for numerator in [free, free.min(denominator), denominator] {
            vector!(v, "split", [amount, numerator, denominator, carry], {
                let mut fraction = carry;
                (split_with_fraction(amount, numerator, denominator, &mut fraction)?, fraction)
            } => (share, fraction) => [share, fraction]);
        }

        let (public, funding) = (v.int(70), v.int(70));
        let interest = public + funding;
        let (free, near) = (v.int(72), v.near(interest, 1.0));
        let unpaid = v.pick(&[free, near, interest]).min(interest);
        let ledger = InterestLedger {
            public_recognized: public,
            funding_recognized: funding,
            protocol_unpaid: unpaid,
            ..InterestLedger::default()
        };
        let removed = v.near(interest / 3, 1.0);
        for removed in [removed, interest] {
            let paid = v.near(removed / 2, 1.0).min(u64::MAX.into()) as u64;
            for paid in [paid, removed.min(u64::MAX.into()) as u64] {
                vector!(v, "protocol_shares", [unpaid, interest, removed, u128::from(paid)],
                    ledger.protocol_shares(removed, paid)? => (share, written) => [share, written]);
            }
            let paid = removed.min(u64::MAX.into()) as u64;
            vector!(v, "protocol_bound", [unpaid, interest, u128::from(paid)],
                ledger.protocol_share_bound(paid)? => out => [out]);
        }
        steps(&mut v);
    }
}

/// The fields of `Interest.Side`, in its order.
fn side_fields(market: &Market) -> Vec<u128> {
    let (reserves, ledger) = (&market.base_side.reserves, &market.base_side.fees.ledger);
    vec![
        reserves.live_reserve,
        reserves.cash_reserve.into(),
        ledger.public_recognized,
        ledger.funding_recognized,
        ledger.credited,
        ledger.protocol_unpaid,
        ledger.deficit,
        ledger.protocol_pending.into(),
    ]
}

/// Records one ledger step on a copy: the side before, the step's inputs,
/// then the side after, LP principal and what the step returned.
fn step(
    v: &mut Vectors,
    name: &str,
    market: &Market,
    input: &[u128],
    call: impl FnOnce(&mut Market) -> Result<Vec<u128>>,
) {
    let mut fields = side_fields(market);
    fields.extend(input);
    v.line(name, &fields, || {
        let mut next = market.clone();
        let returned = call(&mut next)?;
        let mut out = side_fields(&next);
        out.push(next.base_side.curve_reserve()?.into());
        out.extend(returned);
        Ok(out.iter().map(|n| n.to_string()).collect())
    });
}

/// A base side with public and hLP debt, any interest and any claims on it.
fn indebted(v: &mut Vectors) -> Market {
    let bits = v.pick(&[8, 30, 55]);
    let [cash, principal, public, held, funding, claims, near] = std::array::from_fn(|_| v.small(bits));
    let mut market = Market::default();
    market.base_side.reserves.cash_reserve = cash;
    market.base_side.reserves.live_reserve = u128::from(cash) + u128::from(principal) + u128::from(public);
    market.base_side.shares.srlp_supply = 1 << 40;
    // At an index of one, debt shares are debt atoms.
    market.debt.base_borrow_index_nad = NAD.into();
    market.debt.fixed_base_principal = principal;
    market.debt.fixed_base_shares = u128::from(principal) + u128::from(public);
    market.quote_hlp_vault.debt_principal = held;
    market.quote_hlp_vault.debt_shares = u128::from(held) + u128::from(funding);
    market.protocol_interest_markup_bps = v.rng.gen_range(0..=BPS_DENOMINATOR);
    let ledger = &mut market.base_side.fees.ledger;
    ledger.public_recognized = public.into();
    ledger.funding_recognized = funding.into();
    ledger.protocol_unpaid = v.pick(&[near, near / 2, 0]).min(public + funding).into();
    ledger.credited = claims.into();
    ledger.protocol_fraction_q64 = v.small(64);
    ledger.protocol_pending = v.small(20);
    // Every instruction leaves LP principal at zero or above.
    let deficit = market.base_side.unrecorded_interest_deficit().unwrap();
    market.base_side.fees.ledger.deficit = deficit;
    market
}

fn steps(v: &mut Vectors) {
    let market = indebted(v);
    let ledger = market.base_side.fees.ledger;
    let markup = market.protocol_interest_markup_bps;
    let gross = v.small(50);
    for (source, code) in [(InterestSource::Public, 0), (InterestSource::Funding, 1)] {
        let input = [code, gross.into(), markup.into(), ledger.protocol_fraction_q64.into()];
        step(v, "step_credit", &market, &input, |next| {
            if source == InterestSource::Public {
                // Accrual raises the live reserve before it credits.
                next.base_side.reserves.live_reserve += u128::from(gross);
            }
            next.credit_interest(MarketAsset::Base, source, gross.into(), false)?;
            Ok(vec![next.base_side.fees.ledger.protocol_fraction_q64.into()])
        });
    }

    // A repayment, a default or anything between: `removed` interest and
    // `principal` leave, `cash` comes in and `paid` of it is interest.
    let (public, funding) = (ledger.public_recognized as u64, ledger.funding_recognized as u64);
    let (free, all) = (v.small(64).min(public), v.pick(&[public, 0]));
    let removed = v.pick(&[free, free, all]);
    let principal = v.pick(&[
        0,
        market.debt.fixed_base_principal,
        market.debt.fixed_base_principal / 3,
    ]);
    let debt = removed + principal;
    let cash = v.near(debt.into(), 1.0).min(debt.into()) as u64;
    let cash = v.pick(&[cash, debt, debt]);
    let paid = v.pick(&[cash.min(removed), cash.min(removed) / 2]);
    step(
        v,
        "step_public",
        &market,
        &[cash, paid, debt, removed].map(u128::from),
        |next| {
            next.debt.fixed_base_shares -= u128::from(debt);
            next.debt.fixed_base_principal -= principal;
            let (share, loss) = next.settle_public_debt(MarketAsset::Base, cash, paid, debt)?;
            Ok(vec![share.into(), loss.into()])
        },
    );

    let free = v.small(64).min(funding);
    let removed = v.pick(&[funding, funding / 2, free]);
    let paid = v.pick(&[removed, removed / 3, 0]);
    for (policy, code) in [(ProtocolCash::Required, 0), (ProtocolCash::IfCashAllows, 1)] {
        // The caller books the payment; without it, cash may not cover the share.
        for booked in [paid, 0] {
            step(
                v,
                "step_funding",
                &market,
                &[booked, paid, removed - paid, code].map(u128::from),
                |next| {
                    next.base_side.reserves.cash_reserve += booked;
                    next.base_side.reserves.live_reserve += u128::from(booked);
                    let out = next.settle_funding_interest(MarketAsset::Base, paid, removed - paid, policy)?;
                    Ok([
                        out.protocol_paid,
                        out.written_off,
                        out.protocol_written_off,
                        out.lp_loss,
                    ]
                    .map(u128::from)
                    .to_vec())
                },
            );
        }
    }

    let amount = v.small(60);
    let claim = v.pick(&[amount, amount.min(ledger.credited as u64), ledger.credited as u64]);
    step(v, "step_claim", &market, &[claim.into()], |next| {
        Ok(vec![next.base_side.pay_interest(claim)?.into()])
    });

    // Netting at any index: shares worth the vault's principal and interest.
    let mut market = market;
    let (usual, coarse) = (u128::from(NAD) + v.int(30), u128::from(NAD) + v.int(50));
    let index = v.pick(&[usual, coarse]);
    let vault = &mut market.quote_hlp_vault;
    vault.debt_shares = (vault.debt_shares * u128::from(NAD)).div_ceil(index);
    let (shares, principal) = (vault.debt_shares, u128::from(vault.debt_principal));
    market.debt.base_borrow_index_nad = index;
    let credit = v.pick(&[amount, funding, funding / 2, 1]);
    // The credit is booked before it is netted.
    market.base_side.fees.ledger.credited += u128::from(credit);
    step(
        v,
        "step_net",
        &market,
        &[shares, principal, index, credit.into()],
        |next| {
            let netted = next.net_vault_funding(MarketAsset::Base, credit)?;
            Ok(vec![netted.into(), next.quote_hlp_vault.debt_shares])
        },
    );
}
