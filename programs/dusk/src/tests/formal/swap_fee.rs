use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::swap_fee -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn swap_fee() {
    let mut v = Vectors::new("swap_fee");
    for _ in 0..4_000 * v.scale {
        // No longer recorded: `output_fee` (`output_denominated_dynamic_fee`, the
        // fee of the removed one-token setting when it fell on the output) and
        // `compounded` (`split_compounded_swap_fee`, removed with compounding).
        #[cfg(any())]
        {
            let (gross_out, gross_in) = (v.small(64), v.small(64));
            let (free, near) = (v.small(64), v.near(u128::from(gross_in) / 50, 4.0) as u64);
            let signal = v.pick(&[0, free, near, near]);
            let (volatility, coefficient) = (v.small(34), v.near(NAD.into(), 5.0) as u64);
            let base_bps = v.rng.gen_range(0..=1_000_u16);
            let config = DynamicFeeConfig {
                volatility_coefficient_nad: v.pick(&[0, coefficient, coefficient]),
                divergence_fee_share_cap_bps: v.rng.gen_range(0..=5_000),
                volatility_fee_share_cap_bps: v.rng.gen_range(0..=5_000),
                ..DynamicFeeConfig::default()
            };
            let input = [
                gross_out,
                gross_in,
                signal,
                volatility,
                base_bps.into(),
                config.volatility_coefficient_nad,
                config.volatility_fee_share_cap_bps.into(),
                config.divergence_fee_share_cap_bps.into(),
            ];
            v.line("output_fee", &input, || {
                let fee = output_denominated_dynamic_fee(gross_out, gross_in, signal, volatility, base_bps, config)?;
                let parts = [
                    fee.base_fee_amount,
                    fee.volatility_surcharge_amount,
                    fee.divergence_surcharge_amount,
                    fee.total_fee_amount,
                ];
                Ok(parts.map(|part| part.to_string()).to_vec())
            });
            let (base, surcharge) = (v.small(64), v.small(64));
            let (protocol, compounding) = (v.rng.gen_range(0..=10_001_u16), v.rng.gen_range(0..=10_001_u16));
            v.line(
                "compounded",
                &[base, surcharge, protocol.into(), compounding.into()],
                || {
                    let split = split_compounded_swap_fee(base, surcharge, protocol, compounding)?;
                    let parts = [
                        split.claimable_base_fee,
                        split.claimable_dynamic_surcharge,
                        split.compounded_base_fee,
                        split.compounded_dynamic_surcharge,
                    ];
                    Ok(parts.map(|part| part.to_string()).to_vec())
                },
            );
        }
        // No longer recorded: `compound` and `compound_plain`
        // (`Market::apply_compounded_tranche_fee`, removed with compounding).
        #[cfg(any())]
        compounded_fee(&mut v);
        inventory(&mut v);
    }
}

/// Who gets a fee that stays in the pool.
#[cfg(any())]
fn compounded_fee(v: &mut Vectors) {
    // Senior always keeps the minimum liquidity.
    let senior = crate::constants::MIN_LIQUIDITY + v.small(60);
    let shares = |v: &mut Vectors| v.near((senior / 4).into(), 2.0) as u64 * v.pick(&[0, 1, 1]);
    let (junior, base_shares, quote_shares) = (shares(v), shares(v), shares(v));
    let total = senior + junior + base_shares + quote_shares;
    let decimals = [v.pick(&[0_u8, 6, 9, 18]), v.pick(&[0_u8, 6, 9, 18])];
    let asset = v.pick(&[MarketAsset::Base, MarketAsset::Quote]);
    let price = v.near(1_000_000_000_000_000_000, 20.0);

    let mut market = Market {
        version: crate::constants::MARKET_LAYOUT_VERSION,
        ..Market::default()
    };
    (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
    market.base_side.shares.srlp_supply = total;
    market.base_hlp_vault.srlp_shares = base_shares;
    market.quote_hlp_vault.srlp_shares = quote_shares;
    market.tranches.junior_reserve_shares = junior;
    market.tranches.junior_receipt_supply = junior;
    market.tranches.junior_compound_carry_q64 = v.small(64);
    market.tranche_policy.junior_income_share_bps = v.rng.gen_range(0..=10_000);
    let fees = &mut market.side_mut(asset).fees.junior;
    fees.initialized = v.rng.gen_ratio(9, 10);
    fees.carry.swap_remainder_bps = v.rng.gen_range(0..10_000);
    let carry = fees.carry.swap_remainder_bps;

    // The other token is worth about as much at the end price.
    let ordinary_base = v.int(90) + 1;
    let worth = Price::value_at(ordinary_base, price, Rounding::Down)
        .unwrap_or(1)
        .min(1 << 100);
    let ordinary_quote = v.near(worth, 3.0) + 1;
    let equity = |v: &mut Vectors, shares: u64, reserve: u128| if shares == 0 { 0 } else { v.near(reserve / 4, 2.0) };
    let start = IntegratedCurveState {
        ordinary_base,
        ordinary_quote,
        base_hlp_equity: equity(v, base_shares, ordinary_base),
        quote_hlp_equity: equity(v, quote_shares, ordinary_quote),
        ordinary_base_book_offset: v.pick(&[0, 0, 1, -1]) * (v.near(ordinary_base / 50, 2.0) as i128),
        ordinary_quote_book_offset: v.pick(&[0, 0, 1, -1]) * (v.near(ordinary_quote / 50, 2.0) as i128),
        frozen_hlp_mask: v.pick(&[0, 0, 0, 1, 2, 3]),
        ..IntegratedCurveState::default()
    };
    let (book_base, book_quote) = start.book_ordinary().unwrap();
    let side = usize::from(asset == MarketAsset::Quote);
    let atom = 10_u128.pow(u32::from(decimals[0].max(decimals[1]).max(12) - decimals[side]));
    let usual = v
        .near([ordinary_base, ordinary_quote][side] / atom / 1_000, 4.0)
        .min(u64::MAX.into()) as u64;
    let (dust, free) = (v.small(20), v.small(64));
    let amount = v.pick(&[usual, usual, usual, dust, free]);
    let claimable_lp = v.near(amount.into(), 2.0).min(u64::MAX.into()) as u64;

    let mut input: Vec<u128> = [total, junior, base_shares, quote_shares, amount]
        .map(u128::from)
        .to_vec();
    input.extend([start.frozen_hlp_mask, asset.code(), decimals[0], decimals[1]].map(u128::from));
    input.extend([
        price,
        book_base,
        book_quote,
        start.base_hlp_equity,
        start.quote_hlp_equity,
    ]);
    input.extend([ordinary_base, ordinary_quote]);
    let initialized = market.side(asset).fees.junior.initialized;
    if initialized {
        input.extend([claimable_lp, market.tranches.junior_compound_carry_q64].map(u128::from));
        input.extend([market.tranche_policy.junior_income_share_bps, carry].map(u128::from));
    }
    v.line(if initialized { "compound" } else { "compound_plain" }, &input, || {
        let mut end = start;
        let fee = compounding::CompoundedTrancheFee {
            asset,
            amount,
            claimable_lp,
            price,
        };
        market.apply_compounded_tranche_fee(&start, &mut end, fee)?;
        let mut out = vec![
            end.ordinary_base,
            end.ordinary_quote,
            end.base_hlp_equity,
            end.quote_hlp_equity,
        ];
        if let Some((_, shares, _, remainder, fraction)) = end.junior_compound {
            out.extend([shares, remainder.into(), fraction, end.junior_seed_compound].map(u128::from));
        }
        Ok(out.iter().map(|part| part.to_string()).collect())
    });
}

/// The pool split back into its owners from recorded shares and debts.
fn inventory(v: &mut Vectors) {
    let bits = v.pick(&[40, 60, 85]);
    let reserves = CurveReservesNad {
        base: v.int(bits) + 1,
        quote: v.int(bits) + 1,
    };
    let supply = v.small(50) + 1_000;
    let mut part = || {
        let size = v.pick(&[6, 20, 100]);
        v.near(u128::from(supply) / size, 1.0) as u64
    };
    let shares = [part(), part()];
    let claim = |reserve: u128, shares: u64| reserve / u128::from(supply) * u128::from(shares);
    let debts = [claim(reserves.quote, shares[0]), claim(reserves.base, shares[1])]
        .map(|claim| (v.near(claim, 0.01) + v.int(4)) * v.pick(&[1, 1, 1, 0]));
    let shares = shares.map(|shares| shares * v.pick(&[1, 1, 1, 0]));
    let input = [
        reserves.base,
        reserves.quote,
        supply.into(),
        shares[0].into(),
        shares[1].into(),
        debts[0],
        debts[1],
    ];
    v.line("inventory", &input, || {
        let basis = HlpCurveBasis::from_inventory(reserves, supply, shares[0], shares[1], debts[0], debts[1])?;
        let own = basis.ordinary;
        let mut parts = vec![own.base_reserve.to_string(), own.quote_reserve.to_string()];
        parts.extend([basis.base_hlp_equity, basis.quote_hlp_equity].map(|equity| equity.to_string()));
        Ok(parts)
    });
}
