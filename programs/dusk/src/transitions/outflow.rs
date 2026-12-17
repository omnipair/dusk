//! Outflow circuit breaker transitions. See `OutflowState` in `state/market.rs`
//! and `docs/OUTFLOW_BREAKER.md` for the design and its measured bounds.
//!
//! Invariant, per side s and meter m (cash or custody), over a trailing day:
//! pure outflows − pure inflows + positive mixed excess (output s) − negative
//! mixed excess (input s) ≤ cap(m, s), where the cap is a share of the meter's
//! pessimistic floor. Liquidation units are booked but never refused.
// Meters and sides index parallel 2 x 2 arrays.
#![allow(clippy::needless_range_loop)]

use anchor_lang::prelude::*;
use anchor_spl::{token::Token, token_2022::Token2022};

use crate::{
    constants::{BPS_DENOMINATOR, MS_PER_DAY, NAD, NATURAL_LOG_OF_TWO_NAD, PRICE_SCALE},
    errors::ErrorCode,
    math::{mul_div_ceil_u128, mul_div_u128, price_ema, slots_to_ms, Rounding},
    state::{
        Market, OutflowKind, OutflowState, OUTFLOW_BORROW_SHARE_BPS, OUTFLOW_CASH_METER, OUTFLOW_COLLATERAL_VAULT,
        OUTFLOW_CREDIT_HALF_LIFE_MS, OUTFLOW_CUSTODY_METER, OUTFLOW_FLOOR_FALL_HALF_LIFE_MS,
        OUTFLOW_FLOOR_RISE_HALF_LIFE_MS, OUTFLOW_FLOOR_WARMUP_MS, OUTFLOW_OPERATOR_FLOOR_BPS,
        OUTFLOW_PRICE_EMA_HALF_LIFE_MS,
    },
};

const NAD_U128: u128 = NAD as u128;

// `decay_nad` multiplies a remainder below the half-life by ln 2 in u64,
// which holds for every breaker half-life (the longest is 2.4 days).
const _: () = assert!(OUTFLOW_FLOOR_RISE_HALF_LIFE_MS <= u64::MAX / NATURAL_LOG_OF_TWO_NAD);

/// Retained fraction (NAD) of a value decaying with `half_life_ms` over the
/// elapsed slots, 2^(-dt / half_life), in native u64 arithmetic: whole
/// half-lives shift, and the remainder uses eight terms of e^(-y) for
/// y < ln 2 (truncation under 1.1e-7). It runs on every breaker advance, so
/// it avoids the software u128 divisions of `taylor_exp`.
fn decay_nad(last: u64, slot: u64, half_life_ms: u64) -> u64 {
    let Some(dt) = slots_to_ms(last, slot) else {
        return NAD;
    };
    let half_life_ms = half_life_ms.max(1);
    let halvings = dt / half_life_ms;
    if halvings >= 64 {
        return 0;
    }
    let y = (dt % half_life_ms) * NATURAL_LOG_OF_TWO_NAD / half_life_ms;
    let mut series = NAD;
    for term in (1..=8u64).rev() {
        series = NAD - y * series / (term * NAD);
    }
    series >> halvings
}

/// Balances of the six canonical custody vaults, `[side][reserve, collateral,
/// leverage]`; `None` when the vault is not among the instruction's accounts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CustodyBalances {
    pub amounts: [[Option<u64>; 3]; 2],
}

/// Canonical custody vaults found in one instruction, read before its handler
/// and again after it. Only these six keys count: a token account an attacker
/// creates with the Market PDA as owner is ignored.
pub struct CustodySnapshot<'info> {
    pub before: CustodyBalances,
    accounts: [[Option<AccountInfo<'info>>; 3]; 2],
}

impl<'info> CustodySnapshot<'info> {
    pub fn take(market: &Market, named: &[AccountInfo<'info>], remaining: &[AccountInfo<'info>]) -> Result<Self> {
        let keys = [
            [
                market.base_side.reserve_vault,
                market.base_side.collateral_vault,
                market.outflow.sides[0].leverage_vault,
            ],
            [
                market.quote_side.reserve_vault,
                market.quote_side.collateral_vault,
                market.outflow.sides[1].leverage_vault,
            ],
        ];
        let mut accounts: [[Option<AccountInfo<'info>>; 3]; 2] = Default::default();
        let prefix = |key: &Pubkey| u64::from_le_bytes(key.as_ref()[..8].try_into().unwrap_or_default());
        let prefixes = keys.map(|side| side.map(|key| prefix(&key)));
        // A vault's balance can change only if it is writable.
        for info in named.iter().chain(remaining.iter()).filter(|info| info.is_writable) {
            let candidate = prefix(info.key);
            for side in 0..2 {
                for vault in 0..3 {
                    if prefixes[side][vault] == candidate
                        && accounts[side][vault].is_none()
                        && info.key == &keys[side][vault]
                        && keys[side][vault] != Pubkey::default()
                    {
                        accounts[side][vault] = Some(info.clone());
                    }
                }
            }
        }
        let mut snapshot = Self {
            before: CustodyBalances::default(),
            accounts,
        };
        snapshot.before = snapshot.balances()?;
        Ok(snapshot)
    }

    /// Current balances of the vaults found by `take`.
    pub fn balances(&self) -> Result<CustodyBalances> {
        let mut balances = CustodyBalances::default();
        for side in 0..2 {
            for vault in 0..3 {
                let Some(info) = &self.accounts[side][vault] else {
                    continue;
                };
                // A canonical vault created later in this instruction (the
                // first leverage open on a side) holds nothing yet.
                if info.data_is_empty() {
                    balances.amounts[side][vault] = Some(0);
                    continue;
                }
                require!(
                    *info.owner == Token::id() || *info.owner == Token2022::id(),
                    ErrorCode::InvalidVault
                );
                let data = info.try_borrow_data()?;
                require!(data.len() >= 72, ErrorCode::InvalidVault);
                let mut amount = [0u8; 8];
                amount.copy_from_slice(&data[64..72]);
                // Spendable balance only: a Token-2022 transfer fee withheld in
                // a vault belongs to the mint's withdraw authority, who can
                // sweep it at any time, so it is never counted as custody.
                balances.amounts[side][vault] = Some(u64::from_le_bytes(amount));
            }
        }
        Ok(balances)
    }
}

impl OutflowState {
    /// Effective daily cap of one meter times `BPS_DENOMINATOR`, in
    /// billionths of a raw atom, so the cap check needs no division: the
    /// smaller of the share cap and the operator's absolute cap (never below
    /// the operator floor), and at least one atom while the floor is set.
    fn cap_scaled(&self, meter: usize, side: usize) -> u128 {
        let floor = self.sides[side].meters[meter].floor_nad;
        if floor == 0 {
            return 0;
        }
        let bps = u128::from(BPS_DENOMINATOR);
        let mut cap = floor.saturating_mul(u128::from(self.cap_bps));
        let operator_cap = self.sides[side].operator_cap;
        if operator_cap > 0 {
            let operator_floor = floor.saturating_mul(u128::from(OUTFLOW_OPERATOR_FLOOR_BPS));
            cap = cap.min(
                u128::from(operator_cap)
                    .saturating_mul(NAD_U128 * bps)
                    .max(operator_floor),
            );
        }
        cap.max(NAD_U128 * bps)
    }

    /// Effective daily cap of one meter, in billionths of a raw atom.
    pub fn cap_nad(&self, meter: usize, side: usize) -> u128 {
        self.cap_scaled(meter, side) / u128::from(BPS_DENOMINATOR)
    }

    /// Share of the cap an outflow of `kind` may fill, in basis points.
    fn limit_share_bps(kind: OutflowKind) -> u128 {
        if kind == OutflowKind::Borrow {
            u128::from(OUTFLOW_BORROW_SHARE_BPS)
        } else {
            u128::from(BPS_DENOMINATOR)
        }
    }

    /// Room an outflow of `kind` has on one meter now, in billionths of an
    /// atom: its limit minus the used level (credit adds room).
    pub fn limit_nad(&self, meter: usize, side: usize, kind: OutflowKind) -> u128 {
        self.cap_nad(meter, side) * Self::limit_share_bps(kind) / u128::from(BPS_DENOMINATOR)
    }

    /// Advance the breaker clock to `slot`: price EMA, floors, refill and
    /// credit decay. Every step uses only state stored by earlier
    /// instructions, so nothing done in the current slot moves it.
    /// `seed_price_e18` initializes the price EMA when it is unset.
    pub fn advance(&mut self, slot: u64, seed_price_e18: u128) -> Result<()> {
        let last = self.last_slot;
        require_gte!(slot, last, ErrorCode::InvalidArgument);
        let elapsed_ms = if last == 0 {
            0
        } else {
            slots_to_ms(last, slot).ok_or(ErrorCode::InvalidArgument)?
        };

        // Price EMA: the price that stood over the elapsed interval.
        if self.price_ema_e18 == 0 {
            self.price_ema_e18 = seed_price_e18;
            self.price_ema_remainder_nad = 0;
        } else if elapsed_ms > 0 && self.observed_price_e18 > 0 {
            let alpha = decay_nad(last, slot, OUTFLOW_PRICE_EMA_HALF_LIFE_MS);
            let (price, remainder) = price_ema(
                (self.price_ema_e18, self.price_ema_remainder_nad),
                self.observed_price_e18,
                alpha,
            );
            self.price_ema_e18 = price;
            self.price_ema_remainder_nad = remainder;
        }

        if elapsed_ms > 0 {
            // One decay factor per half-life, shared by every meter.
            let fall_alpha = u128::from(decay_nad(last, slot, OUTFLOW_FLOOR_FALL_HALF_LIFE_MS));
            let rise_alpha = u128::from(decay_nad(last, slot, OUTFLOW_FLOOR_RISE_HALF_LIFE_MS));
            let credit_alpha = u128::from(decay_nad(last, slot, OUTFLOW_CREDIT_HALF_LIFE_MS));
            for side in 0..2 {
                let observed = self.sides[side].observed;
                let cash_obs = u128::from(observed[0]) + u128::from(observed[2]);
                let custody_obs = cash_obs + u128::from(observed[1]);
                for (meter, obs_atoms) in [(OUTFLOW_CASH_METER, cash_obs), (OUTFLOW_CUSTODY_METER, custody_obs)] {
                    // Floor: toward the balance that stood over the interval.
                    let obs = obs_atoms.saturating_mul(NAD_U128);
                    let state = &mut self.sides[side].meters[meter];
                    if state.floor_init_slot == 0 {
                        // Set only from a balance that stood across a slot boundary.
                        if obs > 0 {
                            state.floor_nad = obs;
                            state.floor_init_slot = slot.saturating_add(1);
                        }
                    } else if obs < state.floor_nad {
                        let age_ms = slots_to_ms(state.floor_init_slot - 1, slot).unwrap_or(u64::MAX);
                        state.floor_nad = if age_ms < OUTFLOW_FLOOR_WARMUP_MS {
                            obs
                        } else {
                            obs + (state.floor_nad - obs) * fall_alpha / NAD_U128
                        };
                    } else if obs > state.floor_nad {
                        state.floor_nad = obs - (obs - state.floor_nad) * rise_alpha / NAD_U128;
                    }
                    if state.floor_nad == 0 {
                        state.floor_init_slot = 0;
                    }
                    if self.sides[side].meters[meter].level_nad > 0 {
                        let cap = self.cap_nad(meter, side);
                        let level = &mut self.sides[side].meters[meter].level_nad;
                        let released = mul_div_u128(cap, u128::from(elapsed_ms), u128::from(MS_PER_DAY))?;
                        let remaining = (*level as u128).saturating_sub(released);
                        *level = i128::try_from(remaining).map_err(|_| ErrorCode::MarketMathOverflow)?;
                    } else if self.sides[side].meters[meter].level_nad < 0 {
                        let level = &mut self.sides[side].meters[meter].level_nad;
                        let credit = level.unsigned_abs() * credit_alpha / NAD_U128;
                        *level = -i128::try_from(credit).map_err(|_| ErrorCode::MarketMathOverflow)?;
                    }
                }
            }
        }
        self.last_slot = slot;
        Ok(())
    }
}

impl Market {
    /// Advances the breaker clock alone, before a cap changes, so elapsed
    /// refill closes under the cap that applied to it.
    pub(crate) fn advance_outflow_to(&mut self, slot: u64) -> Result<()> {
        let seed = self.outflow_seed_price();
        self.outflow.advance(slot, seed)
    }

    /// Operator lowers its absolute cap at once; a side left `None` keeps its
    /// cap. Unset (zero) counts as no cap, so any positive value lowers it.
    pub(crate) fn lower_outflow_operator_caps(&mut self, caps: [Option<u64>; 2], slot: u64) -> Result<()> {
        require!(
            caps.iter().any(Option::is_some),
            ErrorCode::ParameterUpdateNotMeaningful
        );
        self.advance_outflow_to(slot)?;
        for (side, cap) in caps.iter().enumerate() {
            if let Some(cap) = *cap {
                let current = self.outflow.sides[side].operator_cap;
                require!(
                    cap > 0 && (current == 0 || cap < current),
                    ErrorCode::InvalidParameterUpdate
                );
                self.outflow.sides[side].operator_cap = cap;
            }
        }
        Ok(())
    }

    fn outflow_seed_price(&self) -> u128 {
        if self.amm.price_ema_e18 > 0 {
            self.amm.price_ema_e18
        } else {
            self.amm.last_trade_price_e18
        }
    }

    /// Converts `amount` raw atoms of side `from` into raw atoms of the other
    /// side at `price_e18` (quote per base at the market amount scale) with
    /// one multiply-divide: the amount scale cancels, so base to quote is
    /// `amount * price * 10^(dq - db) / 1e18` and quote to base is
    /// `amount * 1e18 * 10^(db - dq) / price`. `None` when the price is unset
    /// or the value does not fit; callers count that against the actor.
    fn outflow_convert(&self, from: usize, amount: u128, price_e18: u128, rounding: Rounding) -> Option<u128> {
        if price_e18 == 0 {
            return None;
        }
        let decimals = [self.base_side.asset_decimals, self.quote_side.asset_decimals];
        let (from_decimals, to_decimals) = (decimals[from], decimals[1 - from]);
        let (numerator, mut denominator) = if from == 0 {
            (price_e18, PRICE_SCALE)
        } else {
            (PRICE_SCALE, price_e18)
        };
        let mut value = amount;
        if to_decimals >= from_decimals {
            value = value.checked_mul(10u128.checked_pow(u32::from(to_decimals - from_decimals))?)?;
        } else {
            denominator = denominator.checked_mul(10u128.checked_pow(u32::from(from_decimals - to_decimals))?)?;
        }
        match rounding {
            Rounding::Up => mul_div_ceil_u128(value, numerator, denominator).ok(),
            Rounding::Down => mul_div_u128(value, numerator, denominator).ok(),
        }
    }

    /// Meters one instruction. `before` is read before its handler ran and
    /// `after` once it returned Ok. Reverts `OutflowLimitExceeded` or
    /// `WithdrawalsPaused` as the kind requires.
    pub(crate) fn commit_outflows(
        &mut self,
        before: &CustodyBalances,
        after: &CustodyBalances,
        kind: OutflowKind,
        slot: u64,
    ) -> Result<()> {
        if kind == OutflowKind::None {
            return Ok(());
        }
        anchor_lang::solana_program::log::sol_log_compute_units();
        let seed = self.outflow_seed_price();
        self.outflow.advance(slot, seed)?;
        anchor_lang::solana_program::log::sol_log_compute_units();
        // `[meter][side]` signed raw custody change: the cash meter leaves the
        // lending collateral vault out.
        let mut deltas = [[0i128; 2]; 2];
        for side in 0..2 {
            for vault in 0..3 {
                if let (Some(b), Some(a)) = (before.amounts[side][vault], after.amounts[side][vault]) {
                    let delta = i128::from(a) - i128::from(b);
                    deltas[OUTFLOW_CUSTODY_METER][side] += delta;
                    if vault != OUTFLOW_COLLATERAL_VAULT {
                        deltas[OUTFLOW_CASH_METER][side] += delta;
                    }
                }
            }
        }

        if self.outflow.withdrawals_paused {
            let removes = deltas.iter().flatten().any(|delta| *delta < 0);
            let stopped = match kind {
                OutflowKind::Swap
                | OutflowKind::Liquidation
                | OutflowKind::LiquidationBegin
                | OutflowKind::LiquidationSettle => false,
                OutflowKind::HlpRescue | OutflowKind::HlpRescueBegin | OutflowKind::HlpRescueSettle => true,
                _ => removes,
            };
            require!(!stopped, ErrorCode::WithdrawalsPaused);
        }

        if matches!(kind, OutflowKind::LiquidationBegin | OutflowKind::HlpRescueBegin) {
            for meter in 0..2 {
                for side in 0..2 {
                    let pending = &mut self.outflow.pending_unit[meter][side];
                    *pending = pending
                        .checked_add(deltas[meter][side])
                        .ok_or(ErrorCode::MarketMathOverflow)?;
                }
            }
            self.record_outflow_observations(after);
            return Ok(());
        }
        if matches!(kind, OutflowKind::LiquidationSettle | OutflowKind::HlpRescueSettle) {
            for meter in 0..2 {
                for side in 0..2 {
                    deltas[meter][side] = deltas[meter][side]
                        .checked_add(self.outflow.pending_unit[meter][side])
                        .ok_or(ErrorCode::MarketMathOverflow)?;
                }
            }
            self.outflow.pending_unit = [[0; 2]; 2];
        }

        let mixed_price = match kind {
            OutflowKind::Swap => Some(self.outflow.price_ema_e18),
            kind if kind.books_as_liquidation() => Some(if self.risk.base_price_ema_e18 > 0 {
                self.risk.base_price_ema_e18
            } else {
                self.outflow.price_ema_e18
            }),
            _ => None,
        };
        let mut before_levels = [[0i128; 2]; 2];
        for meter in 0..2 {
            for side in 0..2 {
                before_levels[meter][side] = self.outflow.sides[side].meters[meter].level_nad;
            }
        }
        // Book each meter. Swaps and liquidation units of the mixed shape
        // (one side out, the other in) count the output's excess over the
        // input's EMA value; everything else counts raw.
        let mut raised = [[false; 2]; 2];
        for meter in 0..2 {
            let d = deltas[meter];
            // Both meters see the same change unless a collateral vault moved:
            // book the custody meter as the cash meter was booked.
            if meter == OUTFLOW_CUSTODY_METER && d == deltas[OUTFLOW_CASH_METER] {
                for side in 0..2 {
                    let change = self.outflow.sides[side].meters[OUTFLOW_CASH_METER].level_nad
                        - before_levels[OUTFLOW_CASH_METER][side];
                    let level = &mut self.outflow.sides[side].meters[meter].level_nad;
                    *level = level.checked_add(change).ok_or(ErrorCode::MarketMathOverflow)?;
                    raised[meter][side] = raised[OUTFLOW_CASH_METER][side];
                }
                continue;
            }
            let mixed_shape = (d[0] < 0 && d[1] > 0) || (d[0] > 0 && d[1] < 0);
            if let (Some(price), true) = (mixed_price, mixed_shape) {
                let (out_side, in_side) = if d[0] < 0 { (0, 1) } else { (1, 0) };
                let out = d[out_side].unsigned_abs();
                let inn = d[in_side].unsigned_abs();
                // The input valued in output units rounding down, so the
                // excess rounds against the actor; an unpriceable input
                // offsets nothing.
                let offset = self.outflow_convert(in_side, inn, price, Rounding::Down).unwrap_or(0);
                if out > offset {
                    let excess = (out - offset).saturating_mul(NAD_U128);
                    let level = &mut self.outflow.sides[out_side].meters[meter].level_nad;
                    *level = level.saturating_add(i128::try_from(excess).unwrap_or(i128::MAX));
                    raised[meter][out_side] = true;
                } else {
                    // Credit = input − output valued in input units (rounded
                    // up), never more than the raw input.
                    let used = self.outflow_convert(out_side, out, price, Rounding::Up).unwrap_or(inn);
                    let credit = inn.saturating_sub(used).saturating_mul(NAD_U128);
                    let level = &mut self.outflow.sides[in_side].meters[meter].level_nad;
                    *level = level.saturating_sub(i128::try_from(credit).unwrap_or(i128::MAX));
                }
                continue;
            }
            for side in 0..2 {
                let change = d[side].checked_mul(NAD as i128).ok_or(ErrorCode::MarketMathOverflow)?;
                let level = &mut self.outflow.sides[side].meters[meter].level_nad;
                *level = level.checked_sub(change).ok_or(ErrorCode::MarketMathOverflow)?;
                raised[meter][side] = d[side] < 0;
            }
        }

        anchor_lang::solana_program::log::sol_log_compute_units();
        if !kind.books_as_liquidation() {
            for meter in 0..2 {
                for side in 0..2 {
                    if !raised[meter][side] {
                        continue;
                    }
                    let level = self.outflow.sides[side].meters[meter].level_nad;
                    // level > limit_nad, compared without dividing.
                    let bps = u128::from(BPS_DENOMINATOR);
                    let over = level > 0
                        && level.unsigned_abs().saturating_mul(bps * bps)
                            > self
                                .outflow
                                .cap_scaled(meter, side)
                                .saturating_mul(OutflowState::limit_share_bps(kind));
                    if over {
                        let cap = self.outflow.cap_nad(meter, side);
                        let limit = self.outflow.limit_nad(meter, side, kind);
                        let available = (limit as i128 - before_levels[meter][side]).max(0) as u128 / NAD_U128;
                        let wait_seconds = ((level.unsigned_abs() - limit) * u128::from(MS_PER_DAY / 1_000))
                            .checked_div(cap)
                            .map_or(u64::MAX, |seconds| u64::try_from(seconds).unwrap_or(u64::MAX));
                        msg!(
                            "Outflow cap reached: side {} meter {} available now {} atoms, retry in {} s",
                            side,
                            meter,
                            available,
                            wait_seconds
                        );
                        return err!(ErrorCode::OutflowLimitExceeded);
                    }
                }
            }
        }
        self.record_outflow_observations(after);
        anchor_lang::solana_program::log::sol_log_compute_units();
        Ok(())
    }

    fn record_outflow_observations(&mut self, after: &CustodyBalances) {
        for side in 0..2 {
            for vault in 0..3 {
                if let Some(amount) = after.amounts[side][vault] {
                    self.outflow.sides[side].observed[vault] = amount;
                }
            }
        }
        if self.amm.last_trade_price_e18 > 0 {
            self.outflow.observed_price_e18 = self.amm.last_trade_price_e18;
        }
    }

    /// Room a metered outflow of `kind` has now, `[side][meter]` in raw
    /// atoms, computed on a copy of the breaker state advanced to `slot`
    /// under the global `cap_bps`, as the market's next accrual mirrors it.
    pub fn outflow_available(&self, slot: u64, cap_bps: u16, kind: OutflowKind) -> Result<[[u64; 2]; 2]> {
        let mut state = *self.outflow;
        state.advance(slot, self.outflow_seed_price())?;
        state.cap_bps = cap_bps;
        let mut available = [[0u64; 2]; 2];
        for side in 0..2 {
            for meter in 0..2 {
                let limit = state.limit_nad(meter, side, kind) as i128;
                let room = limit.saturating_sub(state.sides[side].meters[meter].level_nad).max(0) as u128 / NAD_U128;
                available[side][meter] = u64::try_from(room).unwrap_or(u64::MAX);
            }
        }
        Ok(available)
    }
}

#[cfg(test)]
mod tests {
    include!("../tests/transitions/outflow.rs");
}
