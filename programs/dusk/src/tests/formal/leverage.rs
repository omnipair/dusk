use super::*;

include!("vectors.rs");

const ASSETS: [MarketAsset; 2] = [MarketAsset::Base, MarketAsset::Quote];

/// A borrow index between one and about twenty.
fn borrow_index(v: &mut Vectors) -> u128 {
    let (free, small) = (v.rng.gen_range(1.0..20.0_f64), v.rng.gen_range(1.0..1.2_f64));
    let factor = v.pick(&[1.0, small, small, free]);
    (factor * NAD as f64) as u128
}

/// `[live, cash, isolated shares, isolated principal, fixed shares, fixed principal]`.
fn lifecycle_side(state: &LeverageLifecycleState, asset: MarketAsset) -> [u128; 6] {
    match asset {
        MarketAsset::Base => [
            state.base_live_reserve,
            state.base_cash_reserve.into(),
            state.isolated_base_shares,
            state.isolated_base_principal.into(),
            state.fixed_base_shares,
            state.fixed_base_principal.into(),
        ],
        MarketAsset::Quote => [
            state.quote_live_reserve,
            state.quote_cash_reserve.into(),
            state.isolated_quote_shares,
            state.isolated_quote_principal.into(),
            state.fixed_quote_shares,
            state.fixed_quote_principal.into(),
        ],
    }
}

/// The reserve and debt kernel under every policy.
fn lifecycles(v: &mut Vectors) {
    for _ in 0..12_000 * v.scale {
        let asset_in = v.pick(&ASSETS);
        let size = v.rng.gen_range(8..56);
        let index = [borrow_index(v), borrow_index(v)];
        // Buckets of a position and the rest, each owing at least its principal.
        let mut debt = Debt::default();
        (debt.base_borrow_index_nad, debt.quote_borrow_index_nad) = (index[0], index[1]);
        let mut held = [[(0_u128, 0_u64); 2]; 2];
        for (side, asset) in ASSETS.into_iter().enumerate() {
            for (kind, slot) in held[side].iter_mut().enumerate() {
                let mut part = || {
                    let shares = v.int(size);
                    let owed = Debt::shares_to_debt(shares, index[side]).unwrap() as u64;
                    let some = v.rng.gen_range(0..=owed);
                    (shares, v.pick(&[owed, some, some]))
                };
                let (own, rest) = (part(), part());
                let whole = v.rng.gen_ratio(1, 6);
                let rest = if whole { (0, 0) } else { rest };
                *slot = own;
                let (shares, principal) = match (asset, kind) {
                    (MarketAsset::Base, 0) => (&mut debt.isolated_base_shares, &mut debt.isolated_base_principal),
                    (MarketAsset::Quote, 0) => (&mut debt.isolated_quote_shares, &mut debt.isolated_quote_principal),
                    (MarketAsset::Base, _) => (&mut debt.fixed_base_shares, &mut debt.fixed_base_principal),
                    (MarketAsset::Quote, _) => (&mut debt.fixed_quote_shares, &mut debt.fixed_quote_principal),
                };
                (*shares, *principal) = (own.0 + rest.0, own.1 + rest.1);
            }
        }
        let mut start = LeverageLifecycleState {
            base_borrow_index_nad: index[0],
            quote_borrow_index_nad: index[1],
            ..Default::default()
        };
        start.set_debt(debt);
        for (side, asset) in ASSETS.into_iter().enumerate() {
            let owed = debt.isolated_debt(asset).unwrap()
                + Debt::shares_to_debt([debt.fixed_base_shares, debt.fixed_quote_shares][side], index[side]).unwrap();
            let cash = v.near(1_u128 << size, 2.0) as u64;
            *start.cash_reserve_mut(asset) = cash;
            *start.live_reserve_mut(asset) = owed + u128::from(cash);
        }
        let paid = v.small(size);
        let output = asset_in.opposite();
        let side = usize::from(output == MarketAsset::Quote);
        let (own, full_bucket) = (held[side][0], debt.isolated_debt(output).unwrap() as u64);
        let around = v.near(u128::from(full_bucket), 1.0) as u64;
        let loose = v.small(size);
        let out = v.pick(&[around, around, loose]);
        let some = v.small(size) / 1_000;
        let gross = out.saturating_add(v.pick(&[0, some]));
        // A wrong share count or principal now and then: the kernel must refuse or agree.
        let shift = |v: &mut Vectors, value: u128| match v.rng.gen_range(0..30) {
            0 => value + 1,
            1 => value.saturating_sub(1),
            _ => value,
        };
        let (shares, principal) = (shift(v, own.0), shift(v, own.1.into()));
        let (code, policy, rest): (u128, SwapCashPolicy, [u128; 6]) = match v.rng.gen_range(0..6) {
            0 => (0, SwapCashPolicy::Spot, [0; 6]),
            1 => {
                let amount = v.small(size + 2);
                (
                    1,
                    SwapCashPolicy::Borrow {
                        asset: asset_in,
                        amount,
                    },
                    [amount.into(), 0, 0, 0, 0, 0],
                )
            }
            2 => (
                2,
                SwapCashPolicy::Decrease {
                    debt_asset: output,
                    debt_shares: shares,
                    debt_principal: principal,
                },
                [shares, principal, 0, 0, 0, 0],
            ),
            3 => {
                let part = v.rng.gen_range(0..=shares);
                let burn = v.pick(&[shares, part, part, 0]);
                (
                    3,
                    SwapCashPolicy::Close {
                        debt_asset: output,
                        debt_shares: shares,
                        debt_principal: principal,
                        shares_to_burn: burn,
                        // Only the settlement rounding a swap pays reads this;
                        // the lifecycle kernel ignores it.
                        full: burn == shares,
                    },
                    [shares, principal, burn, 0, 0, 0],
                )
            }
            4 => (
                4,
                SwapCashPolicy::Liquidate {
                    debt_asset: output,
                    debt_shares: shares,
                    debt_principal: principal,
                },
                [shares, principal, 0, 0, 0, 0],
            ),
            _ => {
                let (isolated, full) = (v.rng.gen::<bool>(), v.rng.gen::<bool>());
                let own = held[side][usize::from(!isolated)];
                let part = v.rng.gen_range(0..=own.0);
                let burn = if full { own.0 } else { part };
                let bucket = match (isolated, output) {
                    (true, MarketAsset::Base) => debt.isolated_base_shares,
                    (true, MarketAsset::Quote) => debt.isolated_quote_shares,
                    (false, MarketAsset::Base) => debt.fixed_base_shares,
                    (false, MarketAsset::Quote) => debt.fixed_quote_shares,
                };
                let reduced = Debt::aggregate_debt_reduction_for_shares(bucket, burn, index[side]).unwrap_or_default();
                let reduced = shift(v, reduced.into()) as u64;
                let short = v.rng.gen_range(0..=reduced);
                let repayment = v.pick(&[reduced, reduced, short]).min(v.pick(&[out, u64::MAX]));
                let taken = if full { own.1 } else { v.rng.gen_range(0..=own.1) };
                (
                    5,
                    SwapCashPolicy::SettleLiquidation {
                        debt_asset: output,
                        isolated,
                        full,
                        shares: burn,
                        principal_removed: taken,
                        debt_reduced: reduced,
                        repayment,
                        junior_loss_cap: None,
                    },
                    [
                        isolated.into(),
                        full.into(),
                        burn,
                        taken.into(),
                        reduced.into(),
                        repayment.into(),
                    ],
                )
            }
        };
        // The curve reserve only has to cover the output.
        let curve = match policy {
            SwapCashPolicy::Liquidate { .. } | SwapCashPolicy::SettleLiquidation { full: true, .. } => Some(u64::MAX),
            _ => None,
        };
        let indexes = |asset| [index[usize::from(asset == MarketAsset::Quote)]];
        let input: Vec<u128> = [
            &[code][..],
            &indexes(asset_in),
            &lifecycle_side(&start, asset_in),
            &indexes(output),
            &lifecycle_side(&start, output),
            &[paid.into(), out.into(), gross.into()],
            &rest,
        ]
        .concat();
        v.line("lifecycle", &input, || {
            let plan = derive_leverage_lifecycle_plan_from_state(start, policy, asset_in, paid, out, gross, curve)?;
            let t = plan.transition;
            let c = t.clearance;
            let outcome = [
                &lifecycle_side(&plan.post, asset_in)[..],
                &lifecycle_side(&plan.post, output),
                &[
                    t.added_debt_shares,
                    c.shares_burned,
                    c.cash_repaid.into(),
                    c.debt_reduced.into(),
                ],
                &[c.position_principal_reduced.into(), c.interest_paid.into()],
                &[
                    t.writeoff.aggregate_debt_written_off.into(),
                    t.writeoff.principal_written_off.into(),
                ],
            ]
            .concat();
            Ok(outcome.iter().map(ToString::to_string).collect())
        });
    }
}

/// Close slices, opening terms, margin ratios and the basis kept after a debit.
fn positions(v: &mut Vectors, market: &mut Market) {
    for _ in 0..4_000 * v.scale {
        let index = borrow_index(v);
        market.debt.quote_borrow_index_nad = index;
        let shares = v.int(56);
        let owed = Debt::shares_to_debt(shares, index).unwrap();
        let mut position = empty_position();
        position.debt_asset = MarketAsset::Quote.code();
        position.collateral_amount = v.small(64);
        position.debt_shares = shares;
        let part = v.near(owed, 1.0).min(owed);
        position.debt_principal = v.pick(&[owed, part, part, owed + 1]);
        let (free, whole) = (v.rng.gen_range(0..=10_001), BPS_DENOMINATOR);
        let bps = v.pick(&[free, free, free, whole]);
        let input = [
            position.collateral_amount.into(),
            shares,
            position.debt_principal,
            index,
            bps.into(),
        ];
        vector!(v, "close_slice", [input[0], input[1], input[2], input[3], input[4]],
            market.leverage_close_slice(&position, bps)?
                => slice => [slice.collateral_amount, slice.debt_shares, slice.debt_principal]);

        let (margin, multiplier) = (v.small(64), v.rng.gen_range(9_000..=200_000));
        vector!(v, "debt_from_margin", [margin, multiplier],
            leverage_debt_from_margin(margin, multiplier)? => debt => [debt]);

        let value = v.small(64);
        let debt = v.near(value.into(), 0.3) as u64;
        vector!(v, "equity_bps", [value, debt], equity_bps(value, debt)? => bps => [bps]);

        let before = v.small(64);
        position.collateral_amount = v.pick(&[before, before / 2, before / 3, 0]);
        (position.margin_amount, position.margin_remainder_q64) = (v.small(64), v.rng.gen::<u64>());
        let basis = (u128::from(position.margin_amount) << 64) | u128::from(position.margin_remainder_q64);
        let after = position.collateral_amount;
        vector!(v, "held_basis", [basis, before, after], {
            position.release_opening_basis(before)?;
            (u128::from(position.margin_amount) << 64) | u128::from(position.margin_remainder_q64)
        } => kept => [kept]);
    }
}

/// Entry limits, admitted cash and quotes at the admitted depth.
fn admissions(v: &mut Vectors, market: &mut Market) {
    for _ in 0..4_000 * v.scale {
        let decimals = [v.rng.gen_range(0..=12), v.rng.gen_range(0..=12)];
        (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
        let scale = market.amount_decimals().unwrap();
        let unit = decimals.map(|decimals| 10_u128.pow(u32::from(scale - decimals)));

        let (notional, collateral) = (v.small(50), v.small(50));
        let debt_asset = v.pick(&ASSETS);
        let (base, quote) = match debt_asset {
            MarketAsset::Base => (notional, collateral),
            MarketAsset::Quote => (collateral, notional),
        };
        let price = mul_div_u128(
            u128::from(quote) * unit[1],
            PRICE_SCALE,
            (u128::from(base) * unit[0]).max(1),
        );
        let price = price.unwrap_or(PRICE_SCALE);
        let near = v.near(price, 0.01);
        let limit = v.pick(&[near, near, price, price + 1, 1, 0]);
        let input = [
            u128::from(debt_asset == MarketAsset::Quote),
            u128::from(base) * unit[0],
            u128::from(quote) * unit[1],
            limit,
        ];
        vector!(v, "entry_limit", [input[0], input[1], input[2], input[3]],
            require_leverage_entry_limit(market, debt_asset, notional, collateral, limit)? => () => [1]);

        // Depths: the current one is the curve's, the admitted one at most that.
        let current = v.near(1_000_000_000_000_000_000, 5.0);
        let admitted = v.near(current, 1.0).max(1);
        let admitted = v.pick(&[current, admitted, admitted]);
        let concentrated = v.rng.gen_range(0..=current);
        market.amm.concentrated_curve_cache.concentrated_liquidity = concentrated;
        market.amm.concentrated_curve_cache.tail_liquidity = current - concentrated;
        market.risk.observed_curve_depth_nad = current;
        market.risk.curve_depth_ema_nad = current;
        market.risk.admission_curve_depth_nad = admitted;
        let (sold, reserve, other) = (v.small(50), v.small(50).max(1), v.small(50));
        let quote = |amount: u64| -> Result<u64> {
            Ok((u128::from(other) * u128::from(amount) / (u128::from(reserve) + u128::from(amount))) as u64)
        };
        let input = [
            sold.into(),
            admitted.min(current),
            current,
            reserve.into(),
            other.into(),
        ];
        v.line("at_depth", &input, || {
            Ok(vec![market.at_admitted_depth(sold, quote)?.to_string()])
        });

        // The reference depth of a new position.
        let asset = v.pick(&ASSETS);
        let supply = v.small(50).max(2);
        let vaults = [v.rng.gen_range(0..=supply / 2), v.rng.gen_range(0..=supply / 2)];
        (
            market.base_side.shares.srlp_supply,
            market.quote_side.shares.srlp_supply,
        ) = (supply, supply);
        (market.base_hlp_vault.srlp_shares, market.quote_hlp_vault.srlp_shares) = (vaults[0], vaults[1]);
        let mut inputs = [[0_u128; 6]; 2];
        for side in 0..2 {
            let reserve = v.small(50);
            let cash = v.pick(&[reserve, reserve, reserve / 2, reserve / 3]);
            let principal = reserve - cash;
            let other = v.small(48);
            let slot = v.pick(&[principal, principal, other]);
            let offset = i128::try_from(v.int(46) * unit[side]).unwrap() + i128::from(v.rng.gen_range(0..2_u8));
            let offset = v.pick(&[0, offset, -offset]);
            let state = if side == 0 {
                &mut market.base_side
            } else {
                &mut market.quote_side
            };
            state.reserves.cash_reserve = cash;
            state.reserves.live_reserve = reserve.into();
            if side == 0 {
                market.debt.fixed_base_principal = principal;
                market.debt.isolated_base_principal = 0;
                market.debt.slot_base_principal = slot;
                market.amm.hlp_funding_base_pricing_offset_nad = offset;
            } else {
                market.debt.fixed_quote_principal = principal;
                market.debt.isolated_quote_principal = 0;
                market.debt.slot_quote_principal = slot;
                market.amm.hlp_funding_quote_pricing_offset_nad = offset;
            }
            inputs[side] = [
                cash.into(),
                reserve.into(),
                slot.into(),
                principal.into(),
                offset.unsigned_abs(),
                unit[side],
            ];
        }
        let price = v.near(1_000_000_000_000_000_000, 6.0).max(1);
        (market.risk.base_price_ema_e18, market.risk.quote_price_ema_e18) = (price, price);
        let first = usize::from(asset == MarketAsset::Quote);
        let ordinary = supply - vaults[0] - vaults[1];
        let input = [
            &inputs[first][..],
            &inputs[1 - first],
            &[ordinary.into(), supply.into(), admitted.min(current), current, price],
        ]
        .concat();
        v.line("reference_depth", &input, || {
            Ok(vec![market.leverage_reference_depth(asset)?.to_string()])
        });
    }
}

/// The decision that admits a position, for debts close to what the checks allow.
fn openings(v: &mut Vectors) {
    for _ in 0..2_000 * v.scale {
        let sides = [
            v.near(1_000_000_000_000, 5.0) as u64,
            v.near(1_000_000_000_000, 5.0) as u64,
        ];
        let mut market = test_market(sides[0], sides[1]);
        let decimals = [v.pick(&[0, 6, 9]), v.pick(&[2, 6, 9])];
        (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
        market.config.swap_fee_bps = v.pick(&[1, 30, 300]);
        let (peak, core, fade) = v.pick(&[(1, 0, 0), (4, 100, 0), (4, 100, 400), (50, 50, 50)]);
        market.config.amm.peak_amplification_nad = peak * NAD;
        (market.config.amm.core_half_width_bps, market.config.amm.fade_width_bps) = (core, fade);
        *market.amm = AmmState::default();
        market.risk = Risk::default();
        if market.prepare_amm_for_swap(1).is_err() || market.refresh_risk().is_err() {
            continue;
        }
        let depth = market.risk.observed_curve_depth_nad;
        let some = v.near(depth, 0.5).min(depth);
        market.risk.admission_curve_depth_nad = v.pick(&[depth, some, some]);
        for average in [
            &mut market.risk.base_price_ema_e18,
            &mut market.risk.quote_price_ema_e18,
            &mut market.risk.directional_base_price_ema_e18,
            &mut market.risk.directional_quote_price_ema_e18,
        ] {
            *average = v.near(*average, 0.05).max(1);
        }

        let mut position = empty_position();
        let side = v.rng.gen_range(0..2_usize);
        let (asset, owed) = (ASSETS[side], ASSETS[1 - side]);
        position.debt_asset = owed.code();
        let part = v.near(u128::from(sides[side]) / 20, 4.0) as u64;
        position.collateral_amount = part.max(1);
        let rest = v.near(part.into(), 1.0) as u64;
        let others = v.pick(&[0, 1, rest, rest]);
        let exposure = position.collateral_amount + others;
        match asset {
            MarketAsset::Base => market.debt.leverage_base_collateral = exposure,
            MarketAsset::Quote => market.debt.leverage_quote_collateral = exposure,
        }
        position.margin_terms =
            crate::state::LeverageMarginTerms::at_entry((v.near(sides[side].into(), 1.0) as u64).max(1)).unwrap();
        let kept = u128::from(position.collateral_amount) * u128::from(NAD) / 4;
        position.margin_terms.admission_equity_collateral_nad = v.pick(&[0, kept, kept / 2]);
        let Ok(required) = position.margin_terms.initial_bps(position.collateral_amount) else {
            continue;
        };
        let (rate, most) = (v.pick(&[0, 0, 100, 5_000]), v.pick(&[u64::MAX, 1_000]));
        let fee = LeverageCollateralFee::new((rate > 0).then(|| TransferFee {
            transfer_fee_basis_points: rate.into(),
            maximum_fee: most.into(),
            ..TransferFee::default()
        }));

        // The program's own quotes: the live sale at the admitted depth and the two emergency sales.
        let closeout = market
            .leverage_admitted_closeout(&position, 1, 0, fee)
            .map_or(-1, i128::from);
        let risk = market.current_risk_at_slot(1).unwrap();
        let (admitted, settlement) = (risk.pessimistic_depth_nad(), risk.settlement_depth_nad());
        let credit = |amount| u128::from(fee.unwind_credit(amount).unwrap());
        let sale = |credit: u128| {
            let reserve_credit = mul_div_ceil_u128(credit, settlement, admitted).unwrap() as u64;
            let request = SwapRequest {
                current_slot: 1,
                current_unix_timestamp: 0,
                asset_in: asset,
                reserve_credit,
                protocol_fee_bps: 0,
            };
            let quote = request.quote_ema_liquidation(&market, &mut None, &mut Default::default());
            let nothing: Error = ErrorCode::InsufficientOutputAmount.into();
            let out = quote.map_or_else(
                |error| if error == nothing { -1 } else { -2 },
                |q| i128::from(q.amount_out),
            );
            [i128::from(reserve_credit), out]
        };
        // Preserve the legacy sampling distribution, including its debt boundary.
        // Only the two separately charged transfers enter the recorded joint sale.
        let sample = sale(credit(exposure));
        let others_sale = if others == 0 { [0, 0] } else { sale(credit(others)) };
        let whole = sale(credit(position.collateral_amount) + credit(others));

        // Each check allows about this much debt.
        let unit = [0, 1].map(|side| market.normalize_amount(1, decimals[side]).unwrap());
        let (average, directional) = match asset {
            MarketAsset::Base => (
                market.risk.base_price_ema_e18,
                market.risk.directional_base_price_ema_e18,
            ),
            MarketAsset::Quote => (
                market.risk.quote_price_ema_e18,
                market.risk.directional_quote_price_ema_e18,
            ),
        };
        let amount = u128::from(fee.unwind_credit(position.collateral_amount).unwrap()) * unit[side];
        let value = Price::value_at(amount, average.min(directional), Rounding::Down).unwrap() / unit[1 - side];
        let left = 10_000 - u128::from(required);
        let marginal = (sample[1].max(0) - others_sale[1].max(0)).max(0) as u128;
        let marginal = mul_div_u128(marginal, admitted, settlement).unwrap();
        let most_debt = (closeout.max(0) as u128 * left / 10_000)
            .min(value * left / 10_000)
            .min(marginal);
        let index = borrow_index(v);
        match owed {
            MarketAsset::Base => market.debt.base_borrow_index_nad = index,
            MarketAsset::Quote => market.debt.quote_borrow_index_nad = index,
        }
        let shares = most_debt * u128::from(NAD) / index;
        let (close, wide) = (v.near(shares, 0.002), v.near(shares, 0.3));
        position.debt_shares = v.pick(&[0, shares, shares + 1, close, close, close, wide]);
        let Ok(debt) = position.debt_amount(&market.debt) else {
            continue;
        };
        let input: Vec<i128> = vec![
            position.collateral_amount.into(),
            exposure.into(),
            debt.into(),
            required.into(),
            rate.into(),
            most.into(),
            closeout,
            average as i128,
            directional as i128,
            unit[side] as i128,
            unit[1 - side] as i128,
            admitted as i128,
            settlement as i128,
            whole[0],
            whole[1],
            others_sale[0],
            others_sale[1],
        ];
        v.line("admission_v2", &input, || {
            Ok(vec![market
                .require_position_initial_leverage_health(&position, 1, 0, fee, 0)?
                .to_string()])
        });

        // Taking collateral out keeps the equity asked for at entry in proportion.
        let amount = v.near(position.collateral_amount.into(), 1.0) as u64;
        let amount = v.pick(&[amount, amount, position.collateral_amount, 1]);
        (position.margin_amount, position.margin_remainder_q64) = (v.small(60), v.rng.gen::<u64>());
        position.margin_terms.admission_equity_collateral_nad = v.int(120);
        let basis = |position: &LeveragePosition| {
            (u128::from(position.margin_amount) << 64) | u128::from(position.margin_remainder_q64)
        };
        let input = [
            position.margin_terms.admission_equity_collateral_nad,
            position.collateral_amount.into(),
            amount.into(),
            exposure.into(),
            basis(&position),
        ];
        v.line("reduce_collateral", &input, || {
            market.reduce_leverage_collateral(&mut position, amount)?;
            let out = [
                position.margin_terms.admission_equity_collateral_nad,
                position.collateral_amount.into(),
                market.leverage_collateral_exposure(asset).into(),
                basis(&position),
            ];
            Ok(out.map(|value| value.to_string()).to_vec())
        });
    }
}

/// `cargo test -p dusk --lib formal::leverage -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn leverage() {
    let mut v = Vectors::new("leverage");
    let mut market = sole_market_pool();
    lifecycles(&mut v);
    positions(&mut v, &mut market);
    admissions(&mut v, &mut market);
    openings(&mut v);
}
