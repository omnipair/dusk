use super::*;
use crate::{
    state::{AmmConfig, LeverageMarginTerms, LeveragePosition},
    transitions::{flash_liquidation::LiquidationPositionRef, liquidity::SwapCashPolicy},
};

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::lending -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn lending() {
    let mut v = Vectors::new("lending");
    for _ in 0..500 * v.scale {
        let Some(market) = market(&mut v) else { continue };
        shadow(&mut v, &market);
        for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
            for _ in 0..4 {
                let mut side = Side::new(&mut v, market.clone(), debt_asset);
                side.loan(&mut v);
                side.liquidation(&mut v);
            }
        }
    }
}

/// A market without hedge vaults whose averages lag behind its curve.
fn market(v: &mut Vectors) -> Option<Market> {
    let decimals = [0, 1].map(|_| v.pick(&[0_u8, 2, 6, 6, 9]));
    let atoms = [0, 1].map(|_| 10_000 + v.small(46));
    let mut market = Market {
        version: MARKET_LAYOUT_VERSION,
        ..Market::default()
    };
    (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
    let supply = (atoms[0] as f64 * atoms[1] as f64).sqrt() as u64 + 2_000;
    for (side, atoms) in [(&mut market.base_side, atoms[0]), (&mut market.quote_side, atoms[1])] {
        side.reserves.cash_reserve = atoms;
        side.reserves.live_reserve = atoms.into();
        side.shares.srlp_supply = supply;
    }
    let index = [0, 1].map(|_| u128::from(NAD) + v.int(33));
    (market.debt.base_borrow_index_nad, market.debt.quote_borrow_index_nad) = (index[0], index[1]);
    market.config.swap_fee_bps = 30;
    market.config.settlement_divergence_bps = 10_000;
    market.config.global_health_contribution_cap_bps = v.pick(&[10_000, 15_000, 15_000, 15_000, 40_000, u16::MAX]);
    let (amplification, core, fade) = v.pick(&[(1, 0, 0), (4, 100, 0), (4, 100, 400), (200, 20, 30)]);
    market.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: core,
        fade_width_bps: fade,
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        ..AmmConfig::default()
    };
    market.prepare_amm_for_swap(0).ok()?;
    market.refresh_risk().ok()?;
    let risk = &mut market.risk;
    for price in [
        &mut risk.base_price_ema_e18,
        &mut risk.quote_price_ema_e18,
        &mut risk.directional_base_price_ema_e18,
        &mut risk.directional_quote_price_ema_e18,
    ] {
        let lag = v.pick(&[0.0, 0.0, 0.1, 2.0]);
        *price = v.near(*price, lag).max(1);
    }
    for depth in [
        &mut risk.observed_curve_depth_nad,
        &mut risk.curve_depth_ema_nad,
        &mut risk.admission_curve_depth_nad,
    ] {
        let lag = v.pick(&[0.0, 0.1, 2.0]);
        *depth = v.near(*depth, lag) * v.pick(&[0, 1, 1, 1]);
    }
    Some(market)
}

fn shadow(v: &mut Vectors, market: &Market) {
    let (risk, cache) = (market.risk, market.amm.concentrated_curve_cache);
    for (side, asset) in [MarketAsset::Base, MarketAsset::Quote].into_iter().enumerate() {
        let [symmetric, directional] = [false, true].map(|with| match (asset, with) {
            (MarketAsset::Base, false) => risk.base_price_ema_e18,
            (MarketAsset::Base, true) => risk.directional_base_price_ema_e18,
            (MarketAsset::Quote, false) => risk.quote_price_ema_e18,
            (MarketAsset::Quote, true) => risk.directional_quote_price_ema_e18,
        });
        vector!(v, "shadow",
            [side, symmetric, directional, cache.tail_liquidity, cache.concentrated_liquidity,
             risk.observed_curve_depth_nad, risk.curve_depth_ema_nad, risk.admission_curve_depth_nad],
            market.pessimistic_virtual_reserves_nad(asset, &risk, true)? => (collateral, debt) => [collateral, debt]);
    }
    let asset = v.pick(&[MarketAsset::Base, MarketAsset::Quote]);
    let bps = v.rng.gen_range(0..=10_000_u16);
    if let (Ok((_, depth)), Ok(reserve)) = (
        market.pessimistic_virtual_reserves_nad(asset.opposite(), &risk, true),
        market.curve_reserve(asset),
    ) {
        let atom = market.normalize_amount(1, market.side(asset).asset_decimals).unwrap();
        vector!(v, "daily_borrow", [depth, atom, reserve, bps],
            market.daily_limit_for_side(asset, bps)? => out => [out]);
    }
}

/// A transfer fee now and an announced one.
fn fees(v: &mut Vectors) -> (LeverageCollateralFee, Vec<u128>) {
    let mut one = || {
        let (rate, most) = (v.rng.gen_range(0..=1_000_u16), v.small(64));
        let (rate, most) = v.pick(&[(0, 0), (0, 0), (0, 0), (rate, most), (rate, u64::MAX)]);
        let fee = spl_token_2022::extension::transfer_fee::TransferFee {
            epoch: 0.into(),
            maximum_fee: most.into(),
            transfer_fee_basis_points: rate.into(),
        };
        (Some(fee), [u128::from(rate), most.into()])
    };
    let ((effective, first), (pending, second)) = (one(), one());
    (
        LeverageCollateralFee::new(effective).with_pending(pending),
        [first, second].concat(),
    )
}

/// One debt token's public debt: a position, and what the others owe.
struct Side {
    market: Market,
    position: BorrowPosition,
    asset: MarketAsset,
    collateral: u64,
    /// Units in an atom of the collateral and of the debt.
    unit: u128,
    atom: u128,
    index: u128,
    /// The others' shares and records.
    shares: u128,
    recorded: HealthContribution,
}

impl Side {
    fn new(v: &mut Vectors, mut market: Market, asset: MarketAsset) -> Self {
        let [unit, atom] =
            [asset.opposite(), asset].map(|a| market.normalize_amount(1, market.side(a).asset_decimals).unwrap());
        let index = market.debt.borrow_index(asset);
        let risk = market.risk;
        let price = market.pessimistic_collateral_price_e18(asset.opposite(), &risk, false);
        let (pool, depth) = market
            .pessimistic_virtual_reserves_nad(asset.opposite(), &risk, true)
            .unwrap_or((1 << 50, 1 << 50));
        let worth = |units: u128| mul_div_u128(units, price, PRICE_SCALE).unwrap_or(u128::MAX);
        let shares_for = |units: u128| (units / atom).min(1 << 60) * u128::from(NAD) / index;

        let part = v.pick(&[2, 10, 100, 1_000, 100_000]);
        let collateral = v.near(pool / unit / part, 1.0).clamp(1, 1 << 62) as u64;
        let ratio = v.rng.gen_range(0.05..1.2_f64);
        let owed = (worth(u128::from(collateral) * unit) as f64 * ratio) as u128;
        let held = shares_for(owed) + v.pick(&[0, 1, 1, 7]);
        let part = v.pick(&[1, 3, 10, 100]);
        let others = shares_for(v.near(depth / part, 1.0) * v.pick(&[0, 1, 1, 1]));
        // Records at the cap or below it, written at another price.
        let mut record = |owed: u128| {
            let spread = v.pick(&[0.0, 0.0, 0.3]);
            let value_nad = v.near(owed.saturating_mul(3) / 2, spread);
            let spread = v.pick(&[0.0, 0.0, 0.3]);
            let atoms = v.near(mul_div_u128(value_nad, PRICE_SCALE, price).unwrap_or(0) / unit, spread);
            HealthContribution {
                collateral: atoms.min(1 << 62) as u64,
                value_nad,
            }
        };
        let own = record(owed);
        let recorded = record(others.saturating_mul(index) / u128::from(NAD) * atom);

        let i = asset.code() as usize;
        let mut position = BorrowPosition::default();
        let then = v.near(index - u128::from(NAD), 1.0).min(index - u128::from(NAD)) + u128::from(NAD);
        let basis = held + v.pick(&[0, 1, 1]) * v.near(held, 1.0);
        position.share_basis[i] = basis;
        position.principal_basis[i] = (basis * then / u128::from(NAD)) as u64;
        let principal = (u128::from(position.principal_basis[i]) * held / basis.max(1)) as u64;
        let cf = v.rng.gen_range(1..=8_500_u16);
        position.liquidation_crowding_nad[i] = v.pick(&[0, 1, 1]) * v.small(30);
        position.set_liquidation_cf_bps(asset, cf);
        *position.principal_mut(asset) = principal;
        let total = [own.collateral + recorded.collateral, principal + (others / 2) as u64];
        match asset {
            MarketAsset::Base => {
                position.quote_collateral = collateral;
                position.fixed_base_shares = held;
                position.global_health_quote_contribution_for_base_debt = own.collateral;
                position.global_health_quote_value_for_base_debt_nad = own.value_nad;
                market.debt.fixed_base_shares = held + others;
                market.debt.global_health_quote_contribution_for_base_debt = total[0];
                market.debt.global_health_quote_value_for_base_debt_nad = own.value_nad + recorded.value_nad;
                market.debt.fixed_base_principal = total[1];
            }
            MarketAsset::Quote => {
                position.base_collateral = collateral;
                position.fixed_quote_shares = held;
                position.global_health_base_contribution_for_quote_debt = own.collateral;
                position.global_health_base_value_for_quote_debt_nad = own.value_nad;
                market.debt.fixed_quote_shares = held + others;
                market.debt.global_health_base_contribution_for_quote_debt = total[0];
                market.debt.global_health_base_value_for_quote_debt_nad = own.value_nad + recorded.value_nad;
                market.debt.fixed_quote_principal = total[1];
            }
        }
        Self {
            market,
            position,
            asset,
            collateral,
            unit,
            atom,
            index,
            shares: others,
            recorded,
        }
    }

    /// Borrowing more and taking collateral out.
    fn loan(&mut self, v: &mut Vectors) {
        let (market, position, asset) = (&self.market, &self.position, self.asset);
        let (risk, i) = (market.risk, asset.code() as usize);
        let held = position.debt_shares(asset);
        let price = market.pessimistic_collateral_price_e18(asset.opposite(), &risk, false);
        let cap = u128::from(market.config.global_health_contribution_cap_bps);
        let own = position.global_health_contribution(asset);
        let debt = Debt::shares_to_debt(held, self.index).unwrap();
        for atoms in [self.collateral, own.collateral, 0] {
            vector!(v, "contribution", [debt, atoms, price, cap, self.unit, self.atom],
                market.debt_capped_global_health_contribution(asset, debt, atoms, &risk)?
                    => out => [out.collateral, out.value_nad]);
        }
        let Ok((pool, depth)) = market.pessimistic_virtual_reserves_nad(asset.opposite(), &risk, true) else {
            return;
        };
        let (recorded, pledged) = (self.recorded, u128::from(self.recorded.collateral));
        let existing = Debt::shares_to_debt(self.shares, self.index).unwrap() * self.atom;
        for total in [existing, existing + debt * self.atom] {
            vector!(v, "side_health",
                [pool, depth, price, cap, self.unit, existing, total, pledged, recorded.value_nad],
                market.global_side_health_with_virtual_reserves(asset, existing, total, recorded, &risk, pool, depth)?
                    => out => [out.effective_existing_debt_nad, u128::from(out.health_bps),
                        out.required_collateral_nad, out.counted_collateral_nad]);
        }

        let (fee, fee_input) = fees(v);
        let all = market.debt.global_health_contribution(asset);
        let input = [
            &[
                pool,
                depth,
                price,
                cap,
                self.unit,
                self.atom,
                self.index,
                self.shares + held,
            ][..],
            &[all.collateral.into(), all.value_nad],
            &fee_input,
            &[held, self.collateral.into(), own.collateral.into(), own.value_nad],
            &[
                position.liquidation_cf_bps(asset).into(),
                position.liquidation_crowding_nad[i].into(),
            ],
        ]
        .concat();
        // Around the credit limit, where it matters.
        let limit = market
            .position_borrow_projection(position, asset, 1, self.collateral, fee, &risk)
            .map_or(0, |p| u128::from(p.terms.max_debt).saturating_sub(debt));
        let (near, free) = (v.near(limit, 0.5) as u64, v.small(50));
        let edge = limit.min(1 << 62) as u64;
        for amount in [near, edge, edge.saturating_sub(1), free] {
            let input = [&input[..], &[amount.into()]].concat();
            v.line("borrow", &input, || {
                let p = market.position_borrow_projection(position, asset, amount, self.collateral, fee, &risk)?;
                let t = p.terms;
                let fits = u128::from(t.max_debt) >= p.projected_position_debt;
                let out = [
                    p.debt_shares,
                    p.aggregate_debt_increase.into(),
                    p.projected_position_debt,
                    p.target_contribution.collateral.into(),
                    p.target_contribution.value_nad,
                    t.max_debt.into(),
                    t.max_cf_bps.into(),
                    t.liquidation_cf_bps.into(),
                    t.effective_existing_debt_nad,
                    t.projected_market_health_bps.into(),
                    t.crowding_nad.into(),
                    fits.into(),
                ];
                Ok(out.map(|x| x.to_string()).to_vec())
            });
        }
        let some = v.rng.gen_range(1..=self.collateral);
        for rest in [self.collateral, some, self.collateral - self.collateral / 10, 1] {
            let input = [&input[..], &[rest.into()]].concat();
            v.line("withdraw", &input, || {
                let p = market.position_withdrawal_projection(position, asset.opposite(), rest, fee)?;
                let out = [
                    p.position_debt,
                    p.target_contribution.collateral.into(),
                    p.target_contribution.value_nad,
                    p.liquidation_cf_bps.into(),
                    p.max_debt.into(),
                ];
                Ok(out.map(|x| x.to_string()).to_vec())
            });
        }
    }

    /// The same position in liquidation, and a leverage position like it.
    fn liquidation(&mut self, v: &mut Vectors) {
        let asset = self.asset;
        let Ok(risk) = self.market.current_risk() else { return };
        let price = self
            .market
            .pessimistic_collateral_price_e18(asset.opposite(), &risk, false);
        let held = self.position.debt_shares(asset);
        let scene = [price, self.unit, self.atom, self.index];

        let (fee, fee_input) = fees(v);
        let cf = u128::from(self.position.liquidation_cf_bps(asset));
        let input = [&scene[..], &fee_input, &[held, self.collateral.into(), cf]].concat();
        v.line("liquidatable", &input, || {
            let p = LiquidationPositionRef::Borrow(&self.position);
            let h = self.market.flash_liquidation_health(&p, asset, fee)?;
            let credit = fee.unwind_credit(self.collateral)?;
            let flagged =
                self.market
                    .is_position_liquidatable_with_risk_and_credit(&self.position, asset, credit, &risk)?;
            let out = [
                h.collateral_value,
                h.debt,
                h.maintenance_bps.into(),
                h.eligible()?.into(),
                flagged.into(),
            ];
            Ok(out.map(|x| x.to_string()).to_vec())
        });
        // What an order that protects the position reads.
        v.line("protection", &[&input[..], &[0]].concat(), || {
            let credit = fee.unwind_credit(self.collateral)?;
            let health = self
                .market
                .borrow_protection_health_bps_with_credit(&self.position, asset, credit)?;
            Ok(vec![health.to_string()])
        });

        // A leverage position owes isolated debt and has its own tiered rate.
        let reference = v.near(u128::from(self.collateral) * 5, 3.0).max(1) as u64;
        let empty = [0; LeveragePosition::INIT_SPACE];
        let mut leverage = LeveragePosition::deserialize(&mut &empty[..]).unwrap();
        leverage.collateral_amount = self.collateral;
        leverage.debt_shares = held;
        leverage.debt_principal = self.position.principal(asset).into();
        leverage.margin_terms = LeverageMarginTerms::at_entry(reference).unwrap();
        leverage.debt_asset = asset.code();
        let debt = &mut self.market.debt;
        match asset {
            MarketAsset::Base => {
                debt.isolated_base_shares = debt.fixed_base_shares;
                debt.isolated_base_principal = debt.fixed_base_principal;
            }
            MarketAsset::Quote => {
                debt.isolated_quote_shares = debt.fixed_quote_shares;
                debt.isolated_quote_principal = debt.fixed_quote_principal;
            }
        }
        let isolated = [
            &scene[..],
            &fee_input,
            &[held, self.collateral.into(), reference.into(), 1],
        ]
        .concat();
        v.line("protection", &isolated, || {
            let credit = fee.unwind_credit(self.collateral)?;
            let health = self.market.leverage_reference_protection_health(&leverage, credit)?;
            Ok(vec![health.to_string()])
        });
        let kind = v.pick(&[0_u128, 1]);
        let margin = [cf, reference.into()][kind as usize];
        let position = match kind {
            0 => LiquidationPositionRef::Borrow(&self.position),
            _ => LiquidationPositionRef::Leverage(&leverage),
        };
        let ((delivery, delivered), (judged, judging), (paid, paying)) = (fees(v), fees(v), fees(v));
        let input = [
            &scene[..],
            &delivered,
            &judging,
            &paying[..2],
            &[held, self.collateral.into(), kind, margin],
        ]
        .concat();
        let half = Debt::shares_to_debt(held / 2, self.index).unwrap();
        let (near, free) = (v.near(half, 1.0) as u64, v.small(50));
        for (full, most) in [(false, u64::MAX), (false, near), (false, free), (true, 0)] {
            let market = &self.market;
            let quote = market.quote_flash_liquidation(&position, asset, most, full, delivery, judged, paid);
            let line = [&input[..], &[full.into(), most.into()]].concat();
            v.line("flash", &line, || {
                let q = quote?;
                let (before, after) = (q.health_before, q.health_after);
                require!(q.rates == before.rates()? && q.full == full, ErrorCode::BrokenInvariant);
                let out = [
                    before.collateral_value.into(),
                    before.debt.into(),
                    before.maintenance_bps.into(),
                    q.rates.buyer_discount_bps.into(),
                    q.payment.into(),
                    q.repayment.into(),
                    q.fee.into(),
                    q.owner_surplus.into(),
                    q.debt_shares_to_burn,
                    q.collateral_debit.into(),
                    q.collateral_credit.into(),
                    after.collateral_value.into(),
                    after.debt.into(),
                    after.maintenance_bps.into(),
                ];
                Ok(out.map(|x: u128| x.to_string()).to_vec())
            });
            let Ok(quote) = market.quote_flash_liquidation(&position, asset, most, full, delivery, judged, paid) else {
                continue;
            };
            // Others borrow and repay before the settlement.
            let mut later = market.clone();
            let total = held + v.near(self.shares, 1.0);
            let shares = match (asset, kind) {
                (MarketAsset::Base, 0) => &mut later.debt.fixed_base_shares,
                (MarketAsset::Base, _) => &mut later.debt.isolated_base_shares,
                (MarketAsset::Quote, 0) => &mut later.debt.fixed_quote_shares,
                (MarketAsset::Quote, _) => &mut later.debt.isolated_quote_shares,
            };
            *shares = total;
            let i = asset.code() as usize;
            let line = [
                &[total, self.index, held, self.position.principal(asset).into()][..],
                &[
                    self.position.principal_basis[i].into(),
                    self.position.share_basis[i],
                    kind,
                    full.into(),
                ],
                &[
                    quote.debt_shares_to_burn,
                    quote.repayment.into(),
                    quote.fee.into(),
                    quote.owner_surplus.into(),
                ],
                &paying[..2],
            ]
            .concat();
            v.line("flash_settled", &line, || {
                let t = later.flash_amm_settlement_terms(&position, asset, quote, paid)?;
                require!(t.obligation <= quote.payment, ErrorCode::BrokenInvariant);
                let a = t.allocation;
                let out = [
                    a.debt,
                    a.principal,
                    a.remaining_debt,
                    t.repayment,
                    t.fee,
                    t.owner_surplus,
                    t.obligation,
                ];
                Ok(out.map(|x| x.to_string()).to_vec())
            });
        }

        // An insolvent position sold to the pool. The pool lent the debt out.
        let mut market = self.market.clone();
        let lent = (Debt::shares_to_debt(held + self.shares, self.index).unwrap()) as u64;
        let reserves = &mut market.side_mut(asset).reserves;
        reserves.cash_reserve = reserves
            .cash_reserve
            .saturating_sub(lent)
            .max(reserves.cash_reserve / 3);
        let Ok(prepared) = market.prepare_emergency_liquidation(
            &position,
            asset,
            self.collateral,
            true,
            delivery,
            judged,
            paid,
            0,
            0,
            1_000,
        ) else {
            return;
        };
        let q = prepared.quote;
        let SwapCashPolicy::SettleLiquidation { junior_loss_cap, .. } = prepared.policy else {
            unreachable!()
        };
        let value = market
            .liquidation_value_at(asset, q.collateral_credit, &market.current_risk().unwrap())
            .unwrap();
        let line = [
            &[
                q.health_before.collateral_value,
                q.health_before.debt,
                q.health_before.maintenance_bps.into(),
            ][..],
            &[
                q.swap_output,
                prepared.allocation.debt,
                prepared.allocation.principal,
                value,
            ],
        ]
        .concat()
        .into_iter()
        .map(u128::from)
        .chain(paying)
        .collect::<Vec<_>>();
        v.line("emergency", &line, || {
            let out = [
                q.reward_credit,
                q.reward_debit,
                q.repayment,
                q.fee,
                q.owner_debit,
                q.owner_credit,
                q.loss.principal_repaid,
                q.loss.interest_paid,
                q.loss.principal_written_off,
                q.loss.interest_canceled,
                junior_loss_cap.unwrap(),
            ];
            Ok(out.map(|x| x.to_string()).to_vec())
        });
    }
}
