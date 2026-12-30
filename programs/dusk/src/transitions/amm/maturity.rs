//! Age changes the price impact paid by an incoming trader. It never
//! changes the stored curve, ownership basis, or the observation price.
use super::*;

// Five nominal minutes under Dusk's slot-derived economic clock.
const WINDOW: u64 = 300_000_u64.div_ceil(crate::constants::TARGET_MS_PER_SLOT);
const TAG: u64 = 1 << 63;

// Counts and start slots are in the six zero-initialized extension words,
// independently for ordinary shares and the two hLP receipt mints. Avoid
// multiplying the deposit by the slot, and round down fractional shares.
fn pending(count: u64, start: u64, slot: u64) -> u64 {
    let remaining = WINDOW.saturating_sub(slot.saturating_sub(start));
    (u128::from(count) * u128::from(remaining) / u128::from(WINDOW)) as u64
}

impl Market {
    pub(crate) fn record_spot_liquidity(&mut self, target: Option<MarketAsset>, amount: u64, deposit: bool) {
        if amount == 0 {
            return;
        }
        let slot = self.current_risk_slot();
        let (i, supply) = match target {
            None => (0, self.ordinary_spot_shares()),
            Some(MarketAsset::Base) => (1, self.base_hlp_vault.hlp_supply),
            Some(MarketAsset::Quote) => (2, self.quote_hlp_vault.hlp_supply),
        };
        let w = &mut self.hlp_funding_limit._reserved;
        if deposit {
            w[i] = pending(w[i], w[3 + i], slot).saturating_add(amount).min(supply);
            w[3 + i] = slot;
        } else {
            // Remove the same fraction as the burn. No reset on exit and
            // no mature holder can clear another holder's pending balance.
            let before = supply.saturating_add(amount);
            w[i] = (u128::from(w[i].min(before)) * u128::from(supply) / u128::from(before)) as u64;
        }
    }

    pub(super) fn ordinary_spot_shares(&self) -> u64 {
        self.base_side
            .shares
            .srlp_supply
            .saturating_sub(self.base_hlp_vault.srlp_shares)
            .saturating_sub(self.quote_hlp_vault.srlp_shares)
    }

    #[inline(never)]
    pub(super) fn maturity_charge(
        &self,
        asset: MarketAsset,
        slot: u64,
        amount: u64,
        headroom: u64,
        participating: [u64; 2],
        state: &IntegratedCurveState,
        geometry: &ConcentratedCurveGeometry,
    ) -> Result<u64> {
        let w = &self.hlp_funding_limit._reserved;
        if amount == 0 || headroom == 0 || (w[0] == 0 && (participating == [0; 2] || (w[1] == 0 && w[2] == 0))) {
            return Ok(0);
        }
        let ordinary = self.ordinary_spot_shares();
        if ordinary == 0 {
            return Ok(0);
        }
        let mut immature = pending(w[0], w[3], slot).min(ordinary);
        let mut supply = ordinary;
        if state.frozen_hlp_mask == 0 {
            for (i, vault) in [(1, &self.base_hlp_vault), (2, &self.quote_hlp_vault)] {
                if vault.hlp_supply > 0 {
                    let count = pending(w[i], w[3 + i], slot).min(vault.hlp_supply);
                    let shares = participating[i - 1];
                    supply = supply.checked_add(shares).ok_or(ErrorCode::SupplyOverflow)?;
                    immature = immature
                        .checked_add((u128::from(count) * u128::from(shares) / u128::from(vault.hlp_supply)) as u64)
                        .ok_or(ErrorCode::SupplyOverflow)?;
                }
            }
        }
        if immature == 0 {
            return Ok(0);
        }
        let start = ConcentratedCurvePoint {
            base_reserve: state.ordinary_base,
            quote_reserve: state.ordinary_quote,
        };
        let direction = match asset {
            MarketAsset::Base => ConcentratedCurveDirection::BaseToQuote,
            MarketAsset::Quote => ConcentratedCurveDirection::QuoteToBase,
        };
        // Same-direction orders in the same slot pay the incremental
        // cumulative fee. Legacy side words never carried a tagged slot.
        let [prior, tag, paid] = self.side(asset).reserved;
        let decimals = self.side(asset).asset_decimals;
        let norm = |n: u64| self.normalize_amount(u128::from(n), decimals);
        let effective = |n: u64| mul_div_u128(norm(n)?, ordinary.into(), supply.into());
        let live = if asset == MarketAsset::Base {
            start.base_reserve
        } else {
            start.quote_reserve
        };
        let (gross, paid, prior) = if tag == (TAG | slot) && effective(prior)? < live {
            match prior.checked_add(paid).and_then(|v| v.checked_add(amount)) {
                Some(x) => (x, paid, effective(prior)?),
                None => (amount, 0, 0),
            }
        } else {
            (amount, 0, 0)
        };
        let total = maturity_fee(geometry, start, direction, effective(gross)?, prior, supply, immature)?;
        let charge =
            self.denormalize_amount_ceil(mul_div_ceil_u128(total, supply.into(), ordinary.into())?, decimals)?;
        Ok(charge.saturating_sub(paid).min(headroom))
    }

    pub(super) fn commit_spot_flow(&mut self, asset: MarketAsset, slot: u64, fee: &SwapFeeBreakdown) -> Result<()> {
        let words = &mut self.side_mut(asset).reserved;
        if fee.maturity_debit == 0 && words[1] != (slot | TAG) {
            return Ok(());
        }
        let [net, _, held] = if words[1] == (slot | TAG) { *words } else { [0; 3] };
        *words = [
            net.saturating_add(fee.amount_in_for_quote)
                .saturating_add(fee.spot_fills.premium[0])
                .saturating_add(fee.spot_fills.premium[1]),
            slot | TAG,
            held.checked_add(fee.maturity_debit).ok_or(ErrorCode::FeeMathOverflow)?,
        ];
        Ok(())
    }
}

impl MarketSide {
    pub(crate) fn deferred_spot_fees(&self) -> u64 {
        if self.reserved[1] & TAG != 0 {
            self.reserved[2]
        } else {
            0
        }
    }

    pub(crate) fn mature_spot_fees(&mut self, slot: u64) {
        if self.reserved[1] & TAG != 0 && (self.reserved[1] & !TAG) < slot {
            self.reserved = [0; 3];
        }
    }
}

// Input removed from a live quote so its output matches an identical
// curve with only mature shares. All quantities are normalized. For one
// segment F(x) = x² p / (R (S-p) + x p). Work in reserve units to avoid
// forming a triple-width product.
#[inline(never)]
fn maturity_fee(
    geometry: &ConcentratedCurveGeometry,
    start: ConcentratedCurvePoint,
    direction: ConcentratedCurveDirection,
    input: u128,
    previous_net: u128,
    supply: u64,
    pending: u64,
) -> Result<u128> {
    let mature = supply - pending;
    if mature == 0 {
        return Ok(input);
    }
    let reverse = match direction {
        ConcentratedCurveDirection::BaseToQuote => ConcentratedCurveDirection::QuoteToBase,
        ConcentratedCurveDirection::QuoteToBase => ConcentratedCurveDirection::BaseToQuote,
    };
    let branch = geometry.branch_for_direction(start, direction);
    let (base, quote) = geometry.effective_reserves(start, branch)?;
    let coordinate = |point: ConcentratedCurvePoint| match direction {
        ConcentratedCurveDirection::BaseToQuote => point.base_reserve,
        ConcentratedCurveDirection::QuoteToBase => point.quote_reserve,
    };
    let effective = match direction {
        ConcentratedCurveDirection::BaseToQuote => base,
        ConcentratedCurveDirection::QuoteToBase => quote,
    };
    // An unrepresentable scaled trade has exhausted the mature depth.
    // The caller still caps its charge at the remaining fee budget.
    if !ratio_lte_full_width(input, u128::MAX, mature.into(), supply.into())? {
        return Ok(input);
    }
    let scaled = mul_div_u128(input, supply.into(), mature.into())?;
    let crosses = geometry
        .next_boundary(start, branch, direction)
        .is_some_and(|edge| coordinate(start).saturating_sub(previous_net).saturating_add(scaled) >= coordinate(edge))
        || (previous_net > 0
            && geometry
                .next_boundary(start, branch, reverse)
                .is_some_and(|edge| coordinate(start).saturating_sub(previous_net) <= coordinate(edge)));
    if !crosses {
        let z = scaled - input;
        let initial = effective.saturating_sub(previous_net);
        if initial == 0 {
            return Ok(input);
        }
        return mul_div_u128(input, z, initial.checked_add(z).ok_or(ErrorCode::FeeMathOverflow)?);
    }
    // Crossing a band: evaluate the scaled input on the same geometry,
    // scale the output back, then invert once. No search or vault rebuild.
    let origin = if previous_net == 0 {
        start
    } else {
        geometry.quote_exact_out(start, previous_net, reverse)?.end
    };
    let out = geometry
        .quote_exact_in_prevalidated(origin, scaled, direction)?
        .amount_out;
    let target = mul_div_u128(out, mature.into(), supply.into())?;
    if target == 0 {
        return Ok(input);
    }
    let net = geometry.quote_exact_out(origin, target, direction)?.amount_in;
    Ok(input.saturating_sub(net))
}
