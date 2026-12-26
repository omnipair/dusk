//! Market-selected on-chain oracle accounts. Authentication and freshness are
//! separate from the bounded market price; a provider report never values a
//! loan independently of executable market pricing.
use crate::{
    constants::{BPS_DENOMINATOR, NAD, ORACLE_FUTURE_TIMESTAMP_TOLERANCE_SECONDS, PRICE_SCALE},
    errors::ErrorCode,
    math::{mul_div_ceil_u128, mul_div_u128},
};
use anchor_lang::{prelude::*, solana_program::hash::hashv};

pub const NORMALIZED_ORACLE_V1: u8 = 1;
pub const PYTH_RATIO_V2: u8 = 2;
pub const PYTH_DIRECT_V3: u8 = 3;
pub const NORMALIZED_RATIO_V4: u8 = 4;
pub const NORMALIZED_ORACLE_MAGIC: [u8; 8] = *b"DOPRV001";
/// 1e-6 in a normalized report's whole-nad price, a 0.1% step.
pub(crate) const MIN_NORMALIZED_LAUNCH_PRICE_NAD: u64 = 1_000;
pub const PYTH_RECEIVER: Pubkey = pubkey!("rec5EKMGg6MxZYaMdyBfgwp4d5rB9T1VQH5pJv5LtFJ");

/// Creation selects an optional policy atomically; omission uses native pricing.
/// The policy, provider and feed identity are immutable after creation.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct OraclePolicy {
    pub format: u8,
    pub provider: Pubkey,
    pub base_account: Pubkey,
    pub quote_account: Pubkey,
    pub base_feed_id: [u8; 32],
    pub quote_feed_id: [u8; 32],
    pub lambda_bps: u16,
    pub adjustment_cap_nad: u64,
    pub max_age_seconds: u32,
    pub max_age_slots: u64,
    pub max_confidence_bps: u16,
    pub max_publish_skew_seconds: u32,
}
impl OraclePolicy {
    pub fn validate(self) -> Result<()> {
        require!(self.lambda_bps < 10_000, ErrorCode::InvalidMarketConfig);
        if self == Self::default() {
            return Ok(());
        }
        require!(self.adjustment_cap_nad > NAD, ErrorCode::InvalidMarketConfig);
        require!(
            self.max_age_seconds > 0 && self.max_age_slots > 0 && self.max_confidence_bps < 10_000,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            self.provider != Pubkey::default()
                && self.base_account != Pubkey::default()
                && self.base_feed_id != [0; 32],
            ErrorCode::InvalidMarketConfig
        );
        require!(
            matches!(
                self.format,
                NORMALIZED_ORACLE_V1 | PYTH_RATIO_V2 | PYTH_DIRECT_V3 | NORMALIZED_RATIO_V4
            ),
            ErrorCode::InvalidMarketConfig
        );
        if matches!(self.format, PYTH_RATIO_V2 | PYTH_DIRECT_V3) {
            require_keys_eq!(self.provider, PYTH_RECEIVER, ErrorCode::InvalidMarketConfig);
        }
        if self.two_feeds() {
            require!(
                self.quote_account != Pubkey::default()
                    && self.quote_feed_id != [0; 32]
                    && self.base_account != self.quote_account
                    && self.base_feed_id != self.quote_feed_id,
                ErrorCode::InvalidMarketConfig
            );
        } else {
            require!(
                self.quote_account == Pubkey::default()
                    && self.quote_feed_id == [0; 32]
                    && self.max_publish_skew_seconds == 0,
                ErrorCode::InvalidMarketConfig
            );
        }
        Ok(())
    }

    pub(crate) fn read(
        self,
        accounts: &[AccountInfo],
        clock: &Clock,
        base_mint: Pubkey,
        quote_mint: Pubkey,
    ) -> Result<OracleObservation> {
        let base = self.read_source(accounts, self.base_account, self.base_feed_id)?;
        let quote = if self.two_feeds() {
            let quote = self.read_source(accounts, self.quote_account, self.quote_feed_id)?;
            self.validate_age(quote.publish_time, quote.posted_slot, clock)?;
            require!(
                base.publish_time.abs_diff(quote.publish_time) <= u64::from(self.max_publish_skew_seconds),
                ErrorCode::OracleInvalidObservation
            );
            if self.format == NORMALIZED_RATIO_V4 {
                require!(
                    base.base_mint == base_mint
                        && quote.base_mint == quote_mint
                        && base.quote_mint != Pubkey::default()
                        && base.quote_mint == quote.quote_mint,
                    ErrorCode::OracleAuthenticationFailed
                );
            }
            Some(quote)
        } else {
            if self.format == NORMALIZED_ORACLE_V1 {
                require_keys_eq!(base.base_mint, base_mint, ErrorCode::OracleAuthenticationFailed);
                require_keys_eq!(base.quote_mint, quote_mint, ErrorCode::OracleAuthenticationFailed);
            }
            None
        };
        self.validate_age(base.publish_time, base.posted_slot, clock)?;
        // A direct report is already denominated in the market quote asset.
        // Two asset reports must share a denomination; no stablecoin peg is assumed.
        let denominator = quote.map_or(1, |q| q.price);
        let denominator_confidence = quote.map_or(0, |q| q.confidence);
        let exponent = base.exponent - quote.map_or(0, |q| q.exponent);
        let price = ratio_price(base.price, denominator, exponent, false)?;
        let lower = ratio_price(
            base.price - base.confidence,
            denominator
                .checked_add(denominator_confidence)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            exponent,
            false,
        )?;
        let upper = ratio_price(
            base.price
                .checked_add(base.confidence)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            denominator - denominator_confidence,
            exponent,
            true,
        )?;
        let confidence = price.abs_diff(lower).max(price.abs_diff(upper));
        require!(price > 0 && confidence < price, ErrorCode::OracleInvalidObservation);
        // `confidence * 10_000 <= price * bps`, exact without a wide product.
        require!(
            confidence <= mul_div_u128(price, u128::from(self.max_confidence_bps), u128::from(BPS_DENOMINATOR))?,
            ErrorCode::OracleInvalidObservation
        );
        Ok(OracleObservation {
            price_e18: price,
            confidence_e18: confidence,
            publish_time: quote.map_or(base.publish_time, |q| base.publish_time.min(q.publish_time)),
            posted_slot: quote.map_or(base.posted_slot, |q| base.posted_slot.min(q.posted_slot)),
            sequence: quote.map_or(base.sequence, |q| base.sequence.min(q.sequence)),
            hash: quote.map_or(base.hash, |q| hashv(&[&base.hash, &q.hash]).to_bytes()),
            source_times: [base.publish_time, quote.map_or(0, |q| q.publish_time)],
            source_slots: [base.posted_slot, quote.map_or(0, |q| q.posted_slot)],
            source_sequences: [base.sequence, quote.map_or(0, |q| q.sequence)],
            source_hashes: [base.hash, quote.map_or([0; 32], |q| q.hash)],
        })
    }

    fn two_feeds(self) -> bool {
        matches!(self.format, PYTH_RATIO_V2 | NORMALIZED_RATIO_V4)
    }

    /// Normalized feeds carry whole-nad prices: a report under
    /// `MIN_NORMALIZED_LAUNCH_PRICE_NAD` (1e-6) moves in steps over 0.1%, so a
    /// market does not launch on one. Pyth reports carry their own exponent.
    pub(crate) fn require_launch_resolution(self, accounts: &[AccountInfo]) -> Result<()> {
        if !matches!(self.format, NORMALIZED_ORACLE_V1 | NORMALIZED_RATIO_V4) {
            return Ok(());
        }
        let quote = self.two_feeds().then_some((self.quote_account, self.quote_feed_id));
        for (key, id) in [(self.base_account, self.base_feed_id)].into_iter().chain(quote) {
            require!(
                self.read_source(accounts, key, id)?.price >= MIN_NORMALIZED_LAUNCH_PRICE_NAD,
                ErrorCode::LaunchPriceOutOfRange
            );
        }
        Ok(())
    }

    fn read_source(self, accounts: &[AccountInfo], key: Pubkey, id: [u8; 32]) -> Result<OracleSource> {
        let account = accounts
            .iter()
            .find(|a| *a.key == key)
            .ok_or(ErrorCode::OracleAccountMissing)?;
        require_keys_eq!(*account.owner, self.provider, ErrorCode::OracleAuthenticationFailed);
        require!(!account.executable, ErrorCode::OracleAuthenticationFailed);
        let data = account.try_borrow_data()?;
        let hash = hashv(&[account.key.as_ref(), &data]).to_bytes();
        let source = match self.format {
            NORMALIZED_ORACLE_V1 | NORMALIZED_RATIO_V4 => {
                let feed =
                    NormalizedOracleV1::try_from_slice(&data).map_err(|_| ErrorCode::OracleAuthenticationFailed)?;
                require!(
                    feed.magic == NORMALIZED_ORACLE_MAGIC && feed.feed_id == id,
                    ErrorCode::OracleAuthenticationFailed
                );
                require!(
                    feed.status == 1 && feed.sequence > 0,
                    ErrorCode::OracleInvalidObservation
                );
                OracleSource {
                    price: feed.price_nad,
                    confidence: feed.confidence_nad,
                    exponent: -9,
                    publish_time: feed.publish_time,
                    posted_slot: feed.publish_slot,
                    sequence: feed.sequence,
                    base_mint: feed.base_mint,
                    quote_mint: feed.quote_mint,
                    hash,
                }
            }
            PYTH_RATIO_V2 | PYTH_DIRECT_V3 => {
                require_keys_eq!(self.provider, PYTH_RECEIVER, ErrorCode::OracleAuthenticationFailed);
                // Pinned PriceUpdateV2 wire layout. Full verification is mandatory.
                // https://github.com/pyth-network/pyth-crosschain/blob/main/target_chains/solana/pyth_solana_receiver_sdk/src/price_update.rs
                require!(
                    data.len() == 133 || data.len() == 134,
                    ErrorCode::OracleAuthenticationFailed
                );
                require!(
                    data[..8] == hashv(&[b"account:PriceUpdateV2"]).to_bytes()[..8]
                        && data[40] == 1
                        && data[41..73] == id,
                    ErrorCode::OracleAuthenticationFailed
                );
                let i64_at = |offset: usize| i64::from_le_bytes(data[offset..offset + 8].try_into().unwrap());
                let price = u64::try_from(i64_at(73)).map_err(|_| ErrorCode::OracleInvalidObservation)?;
                let exponent = i32::from_le_bytes(data[89..93].try_into().unwrap());
                require!((-18..=18).contains(&exponent), ErrorCode::OracleInvalidObservation);
                let publish_time = i64_at(93);
                OracleSource {
                    price,
                    confidence: u64::from_le_bytes(data[81..89].try_into().unwrap()),
                    exponent,
                    publish_time,
                    posted_slot: u64::from_le_bytes(data[125..133].try_into().unwrap()),
                    sequence: u64::try_from(publish_time).map_err(|_| ErrorCode::OracleInvalidObservation)?,
                    base_mint: Pubkey::default(),
                    quote_mint: Pubkey::default(),
                    hash,
                }
            }
            _ => return err!(ErrorCode::OracleAuthenticationFailed),
        };
        require!(
            source.price > 0 && source.confidence < source.price,
            ErrorCode::OracleInvalidObservation
        );
        Ok(source)
    }

    fn validate_age(self, time: i64, slot: u64, clock: &Clock) -> Result<()> {
        // Publisher and cluster clocks drift by a few seconds; a publish time
        // within the tolerance ahead of the cluster is skew, not an invalid
        // observation, and counts as zero age. The posting slot can never be
        // ahead of the cluster.
        require!(
            time > 0
                && time
                    <= clock
                        .unix_timestamp
                        .saturating_add(ORACLE_FUTURE_TIMESTAMP_TOLERANCE_SECONDS)
                && slot <= clock.slot,
            ErrorCode::OracleInvalidObservation
        );
        require!(
            clock.unix_timestamp.saturating_sub(time) <= i64::from(self.max_age_seconds)
                && clock.slot - slot <= self.max_age_slots,
            ErrorCode::OracleStale
        );
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct OracleSource {
    price: u64,
    confidence: u64,
    exponent: i32,
    publish_time: i64,
    posted_slot: u64,
    sequence: u64,
    base_mint: Pubkey,
    quote_mint: Pubkey,
    hash: [u8; 32],
}

/// Provider-owned ABI for a directly denominated base/quote report. A provider
/// or adapter may write this format; Dusk never accepts a caller-owned copy.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct NormalizedOracleV1 {
    pub magic: [u8; 8],
    pub feed_id: [u8; 32],
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
    pub price_nad: u64,
    pub confidence_nad: u64,
    /// Underlying observation time, never adapter refresh time.
    pub publish_time: i64,
    pub publish_slot: u64,
    pub sequence: u64,
    /// 1=open/valid; every other value rejects price-sensitive execution.
    pub status: u8,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct OracleObservation {
    pub price_e18: u128,
    pub confidence_e18: u128,
    pub publish_time: i64,
    pub posted_slot: u64,
    pub sequence: u64,
    pub hash: [u8; 32],
    pub source_times: [i64; 2],
    pub source_slots: [u64; 2],
    /// Independent counters retain replay protection when only one leg updates.
    pub source_sequences: [u64; 2],
    /// Each normalized report is immutable at an already observed counter.
    pub source_hashes: [[u8; 32]; 2],
}
impl OracleObservation {
    pub(crate) fn assert_not_before(self, previous: Self, format: u8) -> Result<()> {
        require!(self.sequence >= previous.sequence, ErrorCode::OracleReplay);
        for i in 0..2 {
            require!(
                self.source_times[i] >= previous.source_times[i] && self.source_slots[i] >= previous.source_slots[i],
                ErrorCode::OracleReplay
            );
            require!(
                self.source_sequences[i] >= previous.source_sequences[i],
                ErrorCode::OracleReplay
            );
            if matches!(format, NORMALIZED_ORACLE_V1 | NORMALIZED_RATIO_V4)
                && self.source_sequences[i] == previous.source_sequences[i]
            {
                require!(
                    self.source_hashes[i] == previous.source_hashes[i],
                    ErrorCode::OracleReplay
                );
            }
        }
        Ok(())
    }
}

/// `base / quote * 10^exponent` as a price at `PRICE_SCALE`. A
/// normalized report's `price_nad` reaches here as a raw value with exponent
/// -9, so the provider ABI keeps its scale whatever the price scale.
fn ratio_price(base: u64, quote: u64, exponent: i32, up: bool) -> Result<u128> {
    require!(quote > 0, ErrorCode::OracleInvalidObservation);
    let scale = 10_u128
        .checked_pow(exponent.unsigned_abs())
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let divide = if up { mul_div_ceil_u128 } else { mul_div_u128 };
    Ok(if exponent >= 0 {
        divide(u128::from(base) * PRICE_SCALE, scale, u128::from(quote))?
    } else {
        let unscaled = divide(u128::from(base), PRICE_SCALE, u128::from(quote))?;
        if up {
            unscaled.div_ceil(scale)
        } else {
            unscaled / scale
        }
    })
}

/// Persisted policy and replay protection. `runtime` occupies zero wire bytes
/// and is reset on every account deserialization, including a second CPI.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Default, InitSpace)]
pub struct OracleState {
    pub policy: OraclePolicy,
    pub last_observation: OracleObservation,
    pub revision: u64,
    /// Recognized native-tail depth cannot grow merely because an OP trade
    /// moves to a different native invariant. Real ordinary LP capital scales
    /// the ceiling through its share supply; losses reduce it immediately.
    pub recognized_tail_liquidity: u128,
    pub recognized_ordinary_supply: u64,
    pub runtime: RuntimePricing,
}
impl Space for Box<OracleState> {
    const INIT_SPACE: usize = OracleState::INIT_SPACE;
}

/// An instruction-local validated capability. It is never recoverable from
/// serialized market bytes, even in the same slot. Every price-sensitive
/// instruction must authenticate the configured on-chain accounts itself.
#[derive(Clone, Default)]
pub struct RuntimePricing {
    // Native account reads allocate no price context. A bound context is
    // shared only by clones within this invocation and has zero wire bytes.
    bound: Option<std::rc::Rc<RuntimeOracleContext>>,
    // An unbound runtime memoizes geometry only once its instruction asks.
    native_geometry: Option<GeometryMemo>,
    // The last curve parameters checked, with what the check derived.
    curve_policy: std::cell::Cell<Option<crate::transitions::amm::ConcentratedCurvePolicy>>,
    /// Set by a trade whose fee funds a depth refill step: its quote keeps
    /// the curve solver it built (`solver_slot`), so the step refits the
    /// curve without rebuilding it.
    pub(crate) keeps_quote_solver: bool,
    solver: std::cell::OnceCell<SolverMemo>,
}
// One heap block per invocation, made only when a quote keeps a solver.
type SolverMemo = std::rc::Rc<std::cell::RefCell<Option<crate::transitions::amm::ConcentratedCurveSolver>>>;
type GeometryMemo = std::rc::Rc<std::cell::RefCell<RecentGeometry>>;

/// The two curves read last. A trade reads the curve it starts on and the one
/// it ends on in turns, so a single entry would be rebuilt at every switch.
/// The pair shares one heap block, made on first use.
#[derive(Default)]
struct RecentGeometry {
    curves: Vec<(
        crate::state::ConcentratedCurveCache,
        crate::transitions::amm::ConcentratedCurveGeometry,
    )>,
    latest: usize,
}

impl RecentGeometry {
    const CURVES: usize = 2;

    /// The kept curve of `cache`, now the one read last.
    fn find(&mut self, cache: &crate::state::ConcentratedCurveCache) -> Option<usize> {
        let found = self.curves.iter().position(|(key, _)| key == cache)?;
        self.latest = found;
        Some(found)
    }
}
struct RuntimeOracleContext {
    observation: OracleObservation,
    policy: OraclePolicy,
    curve: std::cell::RefCell<Option<RuntimeCurve>>,
    geometry: std::cell::OnceCell<GeometryMemo>,
}
#[derive(Clone)]
struct RuntimeCurve {
    parameters: crate::transitions::amm::ConcentratedCurveParameters,
    center: u128,
    policy: OraclePolicy,
    curve: std::rc::Rc<crate::math::op_gamm::BoundedOracleCurve>,
}
impl Space for RuntimePricing {
    const INIT_SPACE: usize = 0;
}
impl AnchorSerialize for RuntimePricing {
    fn serialize<W: std::io::Write>(&self, _: &mut W) -> std::io::Result<()> {
        Ok(())
    }
}
impl AnchorDeserialize for RuntimePricing {
    fn deserialize_reader<R: std::io::Read>(_: &mut R) -> std::io::Result<Self> {
        Ok(Self::default())
    }
}
#[cfg(feature = "idl-build")]
#[derive(AnchorSerialize, AnchorDeserialize)]
struct RuntimePricingWire {}
#[cfg(feature = "idl-build")]
impl anchor_lang::idl::IdlBuild for RuntimePricing {
    fn create_type() -> Option<anchor_lang::idl::types::IdlTypeDef> {
        <RuntimePricingWire as anchor_lang::idl::IdlBuild>::create_type().map(|mut value| {
            value.name = Self::get_full_path();
            value
        })
    }
}
impl RuntimePricing {
    /// Memoize only pure geometry, keyed by every serialized cache field.
    /// This is neither an observation nor permission to price a transaction.
    #[inline(always)]
    pub(crate) fn geometry(
        &self,
        cache: crate::state::ConcentratedCurveCache,
    ) -> Result<crate::transitions::amm::ConcentratedCurveGeometry> {
        let Some(memo) = self.geometry_memo() else {
            return cache.geometry();
        };
        {
            let mut recent = memo.borrow_mut();
            if let Some(found) = recent.find(&cache) {
                return Ok(recent.curves[found].1);
            }
        }
        let geometry = cache.geometry()?;
        self.remember_geometry(cache, geometry);
        Ok(geometry)
    }

    /// Keeps a curve in place of the one read longest ago.
    pub(crate) fn remember_geometry(
        &self,
        cache: crate::state::ConcentratedCurveCache,
        geometry: crate::transitions::amm::ConcentratedCurveGeometry,
    ) {
        let Some(memo) = self.geometry_memo() else {
            return;
        };
        let mut recent = memo.borrow_mut();
        let recent = &mut *recent;
        if recent.find(&cache).is_some() {
            return;
        }
        if recent.curves.len() < RecentGeometry::CURVES {
            recent
                .curves
                .reserve_exact(RecentGeometry::CURVES - recent.curves.len());
            recent.latest = recent.curves.len();
            recent.curves.push((cache, geometry));
        } else {
            recent.latest = RecentGeometry::CURVES - 1 - recent.latest;
            recent.curves[recent.latest] = (cache, geometry);
        }
    }

    #[inline(always)]
    fn geometry_memo(&self) -> Option<&GeometryMemo> {
        match self.bound.as_ref() {
            Some(bound) => Some(bound.geometry.get_or_init(Default::default)),
            None => self.native_geometry.as_ref(),
        }
    }

    /// Give an unbound runtime the memo a bound context already carries, for
    /// the rest of this invocation. The memo is one heap block, so only an
    /// instruction that re-reads the same few curves asks for it.
    pub(crate) fn memoize_native_geometry(&mut self) {
        if self.bound.is_none() && self.native_geometry.is_none() {
            self.native_geometry = Some(Default::default());
        }
    }

    /// `parameters` checked against the protocol's limits, with the numbers the
    /// check derives. The check reads nothing else, so an invocation repeats
    /// it only when the parameters change.
    pub(crate) fn curve_policy(
        &self,
        parameters: crate::transitions::amm::ConcentratedCurveParameters,
    ) -> Result<crate::transitions::amm::ConcentratedCurvePolicy> {
        if let Some(policy) = self.curve_policy.get().filter(|kept| kept.parameters == parameters) {
            return Ok(policy);
        }
        let policy = parameters.policy(crate::state::MAX_AMM_AMPLIFICATION_NAD)?;
        self.curve_policy.set(Some(policy));
        Ok(policy)
    }

    /// The runtime of a market without an oracle. A price-sensitive instruction
    /// reads the same few curves many times, so it remembers them, as a bound
    /// runtime does.
    pub(crate) fn native() -> Self {
        let mut runtime = Self::default();
        runtime.memoize_native_geometry();
        runtime
    }

    /// The runtime of a reference market priced on its native curve alone: no
    /// observation, and nothing remembered but the checked curve policy.
    pub(crate) fn native_reference(&self) -> Self {
        Self {
            curve_policy: self.curve_policy.clone(),
            ..Self::default()
        }
    }

    /// The curve solver a quote kept for this invocation's depth refill step.
    /// A quote (`keep`) gets the slot only if its trade funds a step
    /// (`keeps_quote_solver`), which makes the slot's heap block on first
    /// use; the step reads the slot only if a quote made it. A kept solver
    /// carries its center and policy and is reused only for the same ones.
    pub(crate) fn solver_slot(
        &self,
        keep: bool,
    ) -> Option<std::cell::RefMut<'_, Option<crate::transitions::amm::ConcentratedCurveSolver>>> {
        let memo = if keep {
            self.keeps_quote_solver
                .then(|| self.solver.get_or_init(Default::default))
        } else {
            self.solver.get()
        };
        memo.map(|memo| memo.borrow_mut())
    }

    pub(crate) fn bind(policy: OraclePolicy, observation: OracleObservation) -> Self {
        Self {
            bound: Some(std::rc::Rc::new(RuntimeOracleContext {
                observation,
                policy,
                curve: Default::default(),
                geometry: Default::default(),
            })),
            ..Self::default()
        }
    }
    pub(crate) fn observation(&self) -> Result<OracleObservation> {
        self.bound
            .as_ref()
            .map(|bound| bound.observation)
            .ok_or_else(|| ErrorCode::OracleAccountMissing.into())
    }
    /// The oracle curve this invocation last built, if any, without building
    /// one or reading the oracle.
    pub(crate) fn built_curve(&self) -> Option<std::rc::Rc<crate::math::op_gamm::BoundedOracleCurve>> {
        let bound = self.bound.as_ref()?;
        let memo = bound.curve.borrow();
        memo.as_ref().map(|cached| cached.curve.clone())
    }
    pub(crate) fn curve(
        &self,
        parameters: crate::transitions::amm::ConcentratedCurveParameters,
        center: u128,
        policy: OraclePolicy,
    ) -> Result<std::rc::Rc<crate::math::op_gamm::BoundedOracleCurve>> {
        let bound = self.bound.as_ref().ok_or(ErrorCode::OracleAccountMissing)?;
        require!(bound.policy == policy, ErrorCode::OracleAuthenticationFailed);
        let observation = bound.observation;
        let memo = &bound.curve;
        if let Some(cached) = memo.borrow().as_ref() {
            if cached.parameters == parameters && cached.center == center && cached.policy == policy {
                return Ok(cached.curve.clone());
            }
        }
        // A ramp may inspect the starting, candidate and live shape in one
        // invocation. Reuse buffers only when no quote holds this curve; an
        // outstanding Rc keeps its original immutable geometry.
        {
            let mut slot = memo.borrow_mut();
            if let Some(cached) = slot.as_mut() {
                if let Some(curve) = std::rc::Rc::get_mut(&mut cached.curve) {
                    if let Err(error) = curve.reconfigure(
                        parameters,
                        center,
                        observation.price_e18,
                        policy.lambda_bps,
                        policy.adjustment_cap_nad,
                    ) {
                        // Never associate partially configured workspaces with
                        // their previous key after a fallible update.
                        *slot = None;
                        return Err(error);
                    }
                    cached.parameters = parameters;
                    cached.center = center;
                    cached.policy = policy;
                    return Ok(cached.curve.clone());
                }
            }
        }
        let curve = std::rc::Rc::new(crate::math::op_gamm::BoundedOracleCurve::new(
            parameters,
            center,
            observation.price_e18,
            policy.lambda_bps,
            policy.adjustment_cap_nad,
        )?);
        *memo.borrow_mut() = Some(RuntimeCurve {
            parameters,
            center,
            policy,
            curve: curve.clone(),
        });
        Ok(curve)
    }
}

#[cfg(test)]
mod tests {
    include!("tests/state/oracle.rs");
}
