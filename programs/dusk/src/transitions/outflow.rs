//! Outflow circuit breaker transitions. See `OutflowState` in `state/market.rs`
//! and `docs/OUTFLOW_BREAKER.md` for the design and its measured bounds.
//!
//! A meter permits its burst plus refill earned over elapsed slots.
//! Only the stricter of the market and emergency rates can release use.
//! Inflows never add room. Swaps, liquidations and hLP rescues are not
//! metered. Their balances only feed the floors. No input is a price.
// Meters and sides index parallel 2 x 2 arrays.
#![allow(clippy::needless_range_loop)]

use anchor_lang::prelude::*;
use anchor_spl::{token::Token, token_2022::Token2022};
use spl_token_2022::{
    extension::{transfer_fee::TransferFeeAmount, BaseStateWithExtensions, StateWithExtensions},
    state::Account as Token2022Account,
};

use crate::{
    constants::{BPS_DENOMINATOR, MS_PER_DAY, NAD, NATURAL_LOG_OF_TWO_NAD},
    errors::ErrorCode,
    math::{mul_div_u128, slots_to_ms},
    state::{
        LeveragePosition, Market, MarketAsset, OperatorRiskOverrides, OutflowKind, OutflowState, OUTFLOW_CASH_METER,
        OUTFLOW_COLLATERAL_VAULT, OUTFLOW_CUSTODY_METER, OUTFLOW_FLOOR_FALL_HALF_LIFE_MS,
        OUTFLOW_FLOOR_RISE_HALF_LIFE_MS, OUTFLOW_FLOOR_WARMUP_MS, OUTFLOW_LANE_SHARE_BPS, OUTFLOW_OPERATOR_FLOOR_BPS,
        OUTFLOW_RESERVE_VAULT, RISK_HOUR_MS,
    },
};

const NAD_U128: u128 = NAD as u128;

// `decay_nad` multiplies a remainder below the half-life by ln 2 in u64,
// which holds for every breaker half-life (at most 72 protocol hours).
const _: () = assert!(72 * RISK_HOUR_MS <= u64::MAX / NATURAL_LOG_OF_TWO_NAD);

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
    // The assertion above bounds this product; below, `y` and `series` never
    // exceed NAD, so theirs stays under 2^60. An overflow check would cost a
    // software multiply per term.
    let y = (dt % half_life_ms).wrapping_mul(NATURAL_LOG_OF_TWO_NAD) / half_life_ms;
    let mut series = NAD;
    for term in (1..=8u64).rev() {
        series = NAD - y.wrapping_mul(series) / term.wrapping_mul(NAD);
    }
    series >> halvings
}

// Fixed Borsh layout (299 bytes) in one read and one write: the derived
// field-by-field codec cost about 3k CU on every instruction that loads a
// market. Field order is the derived layout the IDL publishes, pinned by a
// unit test against a derived twin.
#[cfg(not(feature = "idl-build"))]
impl AnchorSerialize for OutflowState {
    fn serialize<W: std::io::Write>(&self, writer: &mut W) -> std::io::Result<()> {
        let mut bytes = [0u8; Self::INIT_SPACE];
        let mut at = 0;
        let mut put = |field: &[u8]| {
            bytes[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        };
        put(&[u8::from(self.withdrawals_paused)]);
        put(&self.cap_bps.to_le_bytes());
        put(&self.last_slot.to_le_bytes());
        for side in &self.sides {
            for meter in &side.meters {
                put(&meter.level_nad.to_le_bytes());
                put(&meter.floor_nad.to_le_bytes());
                put(&meter.floor_init_slot.to_le_bytes());
            }
            for observed in side.observed {
                put(&observed.to_le_bytes());
            }
            put(side.leverage_vault.as_ref());
            put(&side.operator_cap.to_le_bytes());
        }
        writer.write_all(&bytes)
    }
}

#[cfg(not(feature = "idl-build"))]
impl AnchorDeserialize for OutflowState {
    fn deserialize_reader<R: std::io::Read>(reader: &mut R) -> std::io::Result<Self> {
        fn fixed<const N: usize>(field: &[u8]) -> [u8; N] {
            field.try_into().expect("fixed-width field")
        }
        let mut bytes = [0u8; Self::INIT_SPACE];
        reader.read_exact(&mut bytes)?;
        let mut at = 0;
        let mut take = |len: usize| {
            at += len;
            &bytes[at - len..at]
        };
        let withdrawals_paused = match take(1)[0] {
            0 => false,
            1 => true,
            _ => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid bool")),
        };
        let mut state = Self {
            withdrawals_paused,
            cap_bps: u16::from_le_bytes(fixed(take(2))),
            last_slot: u64::from_le_bytes(fixed(take(8))),
            ..Self::default()
        };
        for side in &mut state.sides {
            for meter in &mut side.meters {
                meter.level_nad = u128::from_le_bytes(fixed(take(16)));
                meter.floor_nad = u128::from_le_bytes(fixed(take(16)));
                meter.floor_init_slot = u64::from_le_bytes(fixed(take(8)));
            }
            for observed in &mut side.observed {
                *observed = u64::from_le_bytes(fixed(take(8)));
            }
            side.leverage_vault = Pubkey::new_from_array(fixed(take(32)));
            side.operator_cap = u64::from_le_bytes(fixed(take(8)));
        }
        Ok(state)
    }
}

/// Size of a token account without extensions; a longer Token-2022 account
/// may carry a withheld transfer fee.
const SPL_TOKEN_ACCOUNT_LEN: usize = 165;

/// Balances of the six canonical custody vaults, `[side][reserve, collateral,
/// leverage]`; `None` when the vault is not among the instruction's accounts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CustodyBalances {
    /// Spendable balance: what custody and the floors count.
    pub amounts: [[Option<u64>; 3]; 2],
    /// Token-2022 transfer fee withheld in the vault. Only an instruction's
    /// change counts it, so a move between two canonical vaults that pays a
    /// transfer fee nets to zero instead of metering the fee as an outflow.
    pub withheld: [[u64; 3]; 2],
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
                if *info.owner == Token2022::id() && data.len() > SPL_TOKEN_ACCOUNT_LEN {
                    let account = StateWithExtensions::<Token2022Account>::unpack(&data)?;
                    if let Ok(fee) = account.get_extension::<TransferFeeAmount>() {
                        balances.withheld[side][vault] = u64::from(fee.withheld_amount);
                    }
                }
            }
        }
        Ok(balances)
    }
}

impl OutflowState {
    /// Effective burst cap of one meter times `BPS_DENOMINATOR`, in
    /// billionths of a raw atom, so the cap check needs no division: the
    /// smaller of the share cap and the operator's absolute cap (never below
    /// the operator floor), and at least one atom while the floor is set.
    fn cap_scaled(&self, meter: usize, side: usize, risk: &OperatorRiskOverrides) -> u128 {
        let floor = self.sides[side].meters[meter].floor_nad;
        if floor == 0 {
            return 0;
        }
        let bps = u128::from(BPS_DENOMINATOR);
        let mut share = risk.share_bps();
        if self.cap_bps != 0 {
            share = share.min(self.cap_bps);
        }
        let mut cap = floor.saturating_mul(u128::from(share));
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

    /// Effective burst cap of one meter, in billionths of a raw atom.
    pub fn cap_nad(&self, meter: usize, side: usize, risk: &OperatorRiskOverrides) -> u128 {
        self.cap_scaled(meter, side, risk) / u128::from(BPS_DENOMINATOR)
    }

    // Retain both basis-point factors until the lane share has been applied.
    fn limit_scaled(&self, meter: usize, side: usize, kind: OutflowKind, risk: &OperatorRiskOverrides) -> u128 {
        let share = if matches!(kind, OutflowKind::Borrow | OutflowKind::Payout) {
            if risk.lane_share_bps == 0 {
                OUTFLOW_LANE_SHARE_BPS
            } else {
                risk.lane_share_bps
            }
        } else {
            BPS_DENOMINATOR
        };
        self.cap_scaled(meter, side, risk).saturating_mul(u128::from(share))
    }

    /// Limit an outflow of `kind` may fill the level of one meter to, in
    /// billionths of an atom.
    pub fn limit_nad(&self, meter: usize, side: usize, kind: OutflowKind, risk: &OperatorRiskOverrides) -> u128 {
        let bps = u128::from(BPS_DENOMINATOR);
        self.limit_scaled(meter, side, kind, risk) / (bps * bps)
    }

    // The emergency percentage caps both the burst and one day's refill.
    // Compare exact rates before division. A floor holds at most three u64
    // vaults scaled by NAD, so even the cross-products fit in u128.
    fn refill_terms(&self, meter: usize, side: usize, risk: &OperatorRiskOverrides) -> (u128, u64) {
        let cap = self.cap_nad(meter, side, risk);
        let period = risk.outflow_period_ms();
        if self.cap_bps != 0 && period < MS_PER_DAY && cap != 0 {
            let floor = self.sides[side].meters[meter].floor_nad;
            let emergency = (floor * u128::from(self.cap_bps) / u128::from(BPS_DENOMINATOR)).max(NAD_U128);
            if emergency * u128::from(period) < cap * u128::from(MS_PER_DAY) {
                return (emergency, MS_PER_DAY);
            }
        }
        (cap, period)
    }

    /// Advance the breaker clock to `slot`: floors and refill. Every step uses
    /// only state stored by earlier instructions, so nothing done in the
    /// current slot moves it.
    pub fn advance(&mut self, slot: u64, risk: &OperatorRiskOverrides) -> Result<()> {
        let last = self.last_slot;
        require_gte!(slot, last, ErrorCode::InvalidArgument);
        let elapsed_ms = if last == 0 {
            0
        } else {
            slots_to_ms(last, slot).ok_or(ErrorCode::InvalidArgument)?
        };

        if elapsed_ms > 0 {
            // One decay factor per half-life, shared by every meter.
            let fall_alpha = u128::from(decay_nad(
                last,
                slot,
                OperatorRiskOverrides::hours_ms(risk.floor_fall_hours, OUTFLOW_FLOOR_FALL_HALF_LIFE_MS),
            ));
            let rise_alpha = u128::from(decay_nad(
                last,
                slot,
                OperatorRiskOverrides::hours_ms(risk.floor_rise_hours, OUTFLOW_FLOOR_RISE_HALF_LIFE_MS),
            ));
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
                        state.floor_nad =
                            if age_ms < OperatorRiskOverrides::hours_ms(risk.warmup_hours, OUTFLOW_FLOOR_WARMUP_MS) {
                                obs
                            } else {
                                obs + (state.floor_nad - obs).saturating_mul(fall_alpha) / NAD_U128
                            };
                    } else if obs > state.floor_nad {
                        state.floor_nad = obs - (obs - state.floor_nad).saturating_mul(rise_alpha) / NAD_U128;
                    }
                    if state.floor_nad == 0 {
                        state.floor_init_slot = 0;
                    }
                    if self.sides[side].meters[meter].level_nad > 0 {
                        let (cap, period) = self.refill_terms(meter, side, risk);
                        let released = mul_div_u128(cap, u128::from(elapsed_ms), u128::from(period))?;
                        let level = &mut self.sides[side].meters[meter].level_nad;
                        *level = level.saturating_sub(released);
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
        self.outflow.advance(slot, &self.hlp_funding_limit.risk)
    }

    // Queued cap proposals must be reannounced after an immediate change.
    pub(crate) fn invalidate_pending_outflow_caps(&mut self) -> Result<()> {
        let revision = &mut self.parameter_revisions[crate::state::ParameterFamily::DailyLimits.code() as usize];
        *revision = revision.checked_add(1).ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(())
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
            }
        }
        self.invalidate_pending_outflow_caps()?;
        for (side, cap) in self.outflow.sides.iter_mut().zip(caps) {
            if let Some(cap) = cap {
                side.operator_cap = cap;
            }
        }
        Ok(())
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
        self.outflow.advance(slot, &self.hlp_funding_limit.risk)?;
        // `[meter][side]` signed raw custody change: the cash meter leaves the
        // lending collateral vault out.
        let mut deltas = [[0i128; 2]; 2];
        for side in 0..2 {
            for vault in 0..3 {
                if let (Some(b), Some(a)) = (before.amounts[side][vault], after.amounts[side][vault]) {
                    let delta = i128::from(a) + i128::from(after.withheld[side][vault])
                        - i128::from(b)
                        - i128::from(before.withheld[side][vault]);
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
                OutflowKind::Liquidation => false,
                OutflowKind::HlpRescue => true,
                _ => removes,
            };
            require!(!stopped, ErrorCode::WithdrawalsPaused);
        }

        // Liquidations and hLP rescues are never metered: their input repays
        // what the market is already owed, and weighing it against their
        // output would read a price users can move. Their balances still feed
        // the floors.
        if matches!(kind, OutflowKind::Liquidation | OutflowKind::HlpRescue) {
            self.record_outflow_observations(after);
            return Ok(());
        }

        // Every other instruction raises each meter by its raw outflow. An
        // inflow lowers nothing: a deposit cannot buy room for a later exit.
        let bps = u128::from(BPS_DENOMINATOR);
        let risk = &self.hlp_funding_limit.risk;
        for meter in 0..2 {
            for side in 0..2 {
                let delta = deltas[meter][side];
                if delta >= 0 {
                    continue;
                }
                let before = self.outflow.sides[side].meters[meter].level_nad;
                let level = delta
                    .unsigned_abs()
                    .checked_mul(NAD_U128)
                    .and_then(|outflow| before.checked_add(outflow))
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.outflow.sides[side].meters[meter].level_nad = level;
                // level > limit_nad, compared without dividing.
                let over = level.saturating_mul(bps * bps) > self.outflow.limit_scaled(meter, side, kind, risk);
                if over {
                    let (cap, period) = self.outflow.refill_terms(meter, side, risk);
                    let limit = self.outflow.limit_nad(meter, side, kind, risk);
                    let available = limit.saturating_sub(before) / NAD_U128;
                    let wait_seconds = ((level - limit) * u128::from(period / 1_000))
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
        self.record_outflow_observations(after);
        Ok(())
    }

    /// A swap is not metered, but the floors follow the reserves it moves:
    /// advance the breaker clock (the elapsed interval closes on the stored
    /// balances), then record the post-swap `[base, quote]` reserve vault
    /// balances. Nothing is booked or refused.
    pub(crate) fn observe_swap_reserves(&mut self, reserves: [u64; 2], slot: u64) -> Result<()> {
        self.advance_outflow_to(slot)?;
        for (side, balance) in reserves.into_iter().enumerate() {
            self.outflow.sides[side].observed[OUTFLOW_RESERVE_VAULT] = balance;
        }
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
    }

    /// Room a metered outflow of `kind` has now, `[side][meter]` in raw
    /// atoms, computed on a copy of the breaker state advanced to `slot`
    /// under the global `cap_bps`, as the market's next accrual mirrors it.
    pub fn outflow_available(&self, slot: u64, cap_bps: u16, kind: OutflowKind) -> Result<[[u64; 2]; 2]> {
        let mut state = *self.outflow;
        let risk = &self.hlp_funding_limit.risk;
        state.advance(slot, risk)?;
        state.cap_bps = cap_bps;
        let mut available = [[0u64; 2]; 2];
        for side in 0..2 {
            for meter in 0..2 {
                let limit = state.limit_nad(meter, side, kind, risk);
                let room = limit.saturating_sub(state.sides[side].meters[meter].level_nad) / NAD_U128;
                available[side][meter] = u64::try_from(room).unwrap_or(u64::MAX);
            }
        }
        Ok(available)
    }

    /// Raw atoms a payout of `asset` that its holder cannot size (a harvest,
    /// a referral claim, a repaid leverage withdrawal) may take now: the
    /// smaller room of that side's two meters under the payout share the
    /// commit applies. Such a payout pays at most this and the rest stays owed, so a
    /// claim larger than one day's cap leaves over several days instead of
    /// never. Reverts `OutflowLimitExceeded` when nothing fits.
    pub(crate) fn payout_room(&self, asset: MarketAsset, slot: u64) -> Result<u64> {
        let side = usize::from(asset == MarketAsset::Quote);
        let room = self.outflow_available(slot, self.outflow.cap_bps, OutflowKind::Payout)?[side];
        let room = room[OUTFLOW_CASH_METER].min(room[OUTFLOW_CUSTODY_METER]);
        require!(room > 0, ErrorCode::OutflowLimitExceeded);
        Ok(room)
    }

    /// Raw atoms of `asset` a leverage close or decrease may pay its owner
    /// (and a delegated close its fees) now: the payout room, or 0 when
    /// nothing fits or withdrawals are paused. Never reverts, because a close
    /// never waits for the breaker: what does not fit is parked.
    #[inline(never)]
    pub(crate) fn close_payout_room(&self, asset: MarketAsset, slot: u64) -> Result<u64> {
        if self.outflow.withdrawals_paused {
            return Ok(0);
        }
        let side = usize::from(asset == MarketAsset::Quote);
        let room = self.outflow_available(slot, self.outflow.cap_bps, OutflowKind::Payout)?[side];
        Ok(room[OUTFLOW_CASH_METER].min(room[OUTFLOW_CUSTODY_METER]))
    }

    /// Books `amount` of a realized payout in `position`'s debt asset as
    /// owed to its owner. The tokens stay in the reserve vault, already out of
    /// cash, and leave only through `withdraw_parked_payout`.
    pub(crate) fn park_payout(&mut self, position: &mut LeveragePosition, amount: u64) -> Result<()> {
        if amount == 0 {
            return Ok(());
        }
        let asset = MarketAsset::try_from_code(position.debt_asset)?;
        position.parked_payout = position
            .parked_payout
            .checked_add(amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let reserves = &mut self.side_mut(asset).reserves;
        reserves.parked_payout_liability = reserves
            .parked_payout_liability
            .checked_add(amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(())
    }

    /// Releases `amount` of `position`'s parked payout as it is paid out.
    pub(crate) fn release_parked_payout(&mut self, position: &mut LeveragePosition, amount: u64) -> Result<()> {
        let asset = MarketAsset::try_from_code(position.debt_asset)?;
        position.parked_payout = position
            .parked_payout
            .checked_sub(amount)
            .ok_or(ErrorCode::BrokenInvariant)?;
        let reserves = &mut self.side_mut(asset).reserves;
        reserves.parked_payout_liability = reserves
            .parked_payout_liability
            .checked_sub(amount)
            .ok_or(ErrorCode::BrokenInvariant)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    include!("../tests/transitions/outflow.rs");
}
