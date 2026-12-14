// Stateful invariant fuzzing over Dusk's native market transitions.
//
// Drives random sequences of user operations through `BenchmarkMarket` (the
// same integer state machines the instructions use) and, after every step,
// checks:
//
//   I1  `Market::assert_market_invariants` (the program's own checker; on chain
//       it only runs on a few paths, here it runs after every operation).
//   I2  Reserve custody: each reserve vault, tracked from the exact token
//       movements of every operation, covers what `require_reserve_custody`
//       requires (cash + fee custody + hLP backing + protected recenter +
//       referral/protocol/buyback liabilities + protocol pending).
//   I3  srLP share conservation: supply = MIN_LIQUIDITY + junior tranche
//       reserve shares + LP holder balances + both hLP vaults' srLP shares.
//   I4  Collateral custody: each collateral vault equals the sum of position
//       collateral in that asset.
//   I5  Debt shares: the market's fixed debt shares equal the sum of position
//       shares.
//   I6  Rollback: a rejected operation leaves market and position state
//       byte-for-byte unchanged.
//   I7  No free round trips: adding srLP and removing it in the same slot never
//       returns more than was put in; swapping out and straight back gains at
//       most what the hLP recovery bonus explains (CONCENTRATION.md: a
//       stressed hLP pays swaps that supply its borrowed asset).
//   I8  A user operation never fails with `BrokenInvariant`.
//   I9  Leverage: the leverage collateral vaults equal the market's leverage
//       collateral and the sum over open positions; isolated debt shares
//       equal the sum of position shares; the benchmark's own token
//       bookkeeping agrees with the cash flows it reports.
//
// Run:  cargo test -p dusk --lib --features benchmark stateful_invariants -- --nocapture
// Knobs: DUSK_FUZZ_CASES (proptest cases, default 48), DUSK_FUZZ_SEEDS and
//        DUSK_FUZZ_STEPS (long random walks, defaults 8 x 400),
//        DUSK_FUZZ_CENSUS=1 (count I8 violations per source line instead of
//        stopping at the first; every other invariant still stops the run).
//
// Ignored reproducers (run with `-- --ignored --nocapture`):
//   repro_swaps_revert_with_broken_invariant_at_high_borrow_index  (fails today)
//   trace_round_trip  (a round trip that gains through the recovery bonus)
//
// Funds are minted for users from nothing, capped so every token in existence
// stays below u64::MAX / 2. See docs/INVARIANT_VERIFICATION.md.

use super::*;
use proptest::prelude::*;
use rand::{rngs::StdRng, Rng, SeedableRng};
use std::collections::BTreeMap;

const LPS: usize = 3;
const POSITIONS: usize = 3;

#[derive(Clone, Copy, Debug)]
enum Op {
    Advance {
        slots: u32,
    },
    Swap {
        base_in: bool,
        permille: u16,
    },
    SwapRoundTrip {
        base_in: bool,
        permille: u16,
    },
    AddSrlp {
        lp: u8,
        permille: u16,
    },
    RemoveSrlp {
        lp: u8,
        permille: u16,
    },
    LpRoundTrip {
        permille: u16,
    },
    Deposit {
        pos: u8,
        base: bool,
        permille: u16,
    },
    Withdraw {
        pos: u8,
        base: bool,
        permille: u16,
    },
    Borrow {
        pos: u8,
        base: bool,
        permille: u16,
    },
    Repay {
        pos: u8,
        base: bool,
        permille: u16,
    },
    HlpEnter {
        base: bool,
        permille: u16,
    },
    HlpExit {
        base: bool,
        permille: u16,
    },
    LeverageOpen {
        slot: u8,
        base_debt: bool,
        permille: u16,
        mult: u8,
    },
    LeverageClose {
        slot: u8,
    },
}

const LEVERAGE_SLOTS: usize = 2;
const MULTIPLIERS_BPS: [u64; 4] = [15_000, 20_000, 30_000, 50_000];

fn op_name(op: &Op) -> &'static str {
    match op {
        Op::Advance { .. } => "advance",
        Op::Swap { .. } => "swap",
        Op::SwapRoundTrip { .. } => "swap_round_trip",
        Op::AddSrlp { .. } => "add_srlp",
        Op::RemoveSrlp { .. } => "remove_srlp",
        Op::LpRoundTrip { .. } => "lp_round_trip",
        Op::Deposit { .. } => "deposit_collateral",
        Op::Withdraw { .. } => "withdraw_collateral",
        Op::Borrow { .. } => "borrow",
        Op::Repay { .. } => "repay",
        Op::HlpEnter { .. } => "hlp_enter",
        Op::HlpExit { .. } => "hlp_exit",
        Op::LeverageOpen { .. } => "leverage_open",
        Op::LeverageClose { .. } => "leverage_close",
    }
}

fn op_strategy() -> impl Strategy<Value = Op> {
    let pm = 1_u16..=1000;
    prop_oneof![
        2 => prop_oneof![1_u32..=600, 600_u32..=200_000, Just(5_000_000_u32)].prop_map(|slots| Op::Advance { slots }),
        6 => (any::<bool>(), pm.clone()).prop_map(|(base_in, permille)| Op::Swap { base_in, permille }),
        2 => (any::<bool>(), pm.clone()).prop_map(|(base_in, permille)| Op::SwapRoundTrip { base_in, permille }),
        2 => (0_u8..LPS as u8, pm.clone()).prop_map(|(lp, permille)| Op::AddSrlp { lp, permille }),
        2 => (0_u8..LPS as u8, pm.clone()).prop_map(|(lp, permille)| Op::RemoveSrlp { lp, permille }),
        1 => pm.clone().prop_map(|permille| Op::LpRoundTrip { permille }),
        3 => (0_u8..POSITIONS as u8, any::<bool>(), pm.clone()).prop_map(|(pos, base, permille)| Op::Deposit { pos, base, permille }),
        2 => (0_u8..POSITIONS as u8, any::<bool>(), pm.clone()).prop_map(|(pos, base, permille)| Op::Withdraw { pos, base, permille }),
        3 => (0_u8..POSITIONS as u8, any::<bool>(), pm.clone()).prop_map(|(pos, base, permille)| Op::Borrow { pos, base, permille }),
        2 => (0_u8..POSITIONS as u8, any::<bool>(), pm.clone()).prop_map(|(pos, base, permille)| Op::Repay { pos, base, permille }),
        2 => (any::<bool>(), pm.clone()).prop_map(|(base, permille)| Op::HlpEnter { base, permille }),
        2 => (any::<bool>(), pm.clone()).prop_map(|(base, permille)| Op::HlpExit { base, permille }),
        2 => (0_u8..LEVERAGE_SLOTS as u8, any::<bool>(), pm, 0_u8..4)
            .prop_map(|(slot, base_debt, permille, mult)| Op::LeverageOpen { slot, base_debt, permille, mult }),
        1 => (0_u8..LEVERAGE_SLOTS as u8).prop_map(|slot| Op::LeverageClose { slot }),
    ]
}

fn random_op(rng: &mut StdRng) -> Op {
    match rng.gen_range(0..10) {
        0 => Op::LeverageOpen {
            slot: rng.gen_range(0..LEVERAGE_SLOTS as u8),
            base_debt: rng.gen_bool(0.5),
            permille: rng.gen_range(1..=1000),
            mult: rng.gen_range(0..4),
        },
        1 if rng.gen_bool(0.5) => Op::LeverageClose {
            slot: rng.gen_range(0..LEVERAGE_SLOTS as u8),
        },
        _ => random_core_op(rng),
    }
}

/// The generator before leverage ops existed; `replay` keeps using it so the
/// recorded reproducers (seed 0 at steps 1511 and 1846) stay stable.
fn random_core_op(rng: &mut StdRng) -> Op {
    let pm = rng.gen_range(1..=1000);
    let base = rng.gen_bool(0.5);
    let pos = rng.gen_range(0..POSITIONS as u8);
    match rng.gen_range(0..29) {
        0..=1 => Op::Advance {
            slots: match rng.gen_range(0..10) {
                0..=5 => rng.gen_range(1..=600),
                6..=8 => rng.gen_range(600..=200_000),
                _ => 5_000_000,
            },
        },
        2..=7 => Op::Swap {
            base_in: base,
            permille: pm,
        },
        8..=9 => Op::SwapRoundTrip {
            base_in: base,
            permille: pm,
        },
        10..=11 => Op::AddSrlp {
            lp: rng.gen_range(0..LPS as u8),
            permille: pm,
        },
        12..=13 => Op::RemoveSrlp {
            lp: rng.gen_range(0..LPS as u8),
            permille: pm,
        },
        14 => Op::LpRoundTrip { permille: pm },
        15..=17 => Op::Deposit {
            pos,
            base,
            permille: pm,
        },
        18..=19 => Op::Withdraw {
            pos,
            base,
            permille: pm,
        },
        20..=22 => Op::Borrow {
            pos,
            base,
            permille: pm,
        },
        23..=24 => Op::Repay {
            pos,
            base,
            permille: pm,
        },
        25..=26 => Op::HlpEnter { base, permille: pm },
        _ => Op::HlpExit { base, permille: pm },
    }
}

fn asset(base: bool) -> MarketAsset {
    if base {
        MarketAsset::Base
    } else {
        MarketAsset::Quote
    }
}

fn idx(asset: MarketAsset) -> usize {
    match asset {
        MarketAsset::Base => 0,
        MarketAsset::Quote => 1,
    }
}

fn scale(amount: u64, permille: u16) -> u64 {
    (u128::from(amount) * u128::from(permille) / 1000) as u64
}

fn error_name(error: &anchor_lang::error::Error) -> String {
    match error {
        anchor_lang::error::Error::AnchorError(e) => e.error_name.clone(),
        anchor_lang::error::Error::ProgramError(e) => format!("{:?}", e.program_error),
    }
}

/// Mirrors `instructions::accounts::require_reserve_custody` (private there).
fn required_reserve_custody(side: &MarketSide) -> u128 {
    let fees = &side.fees;
    u128::from(side.reserves.cash_reserve)
        + u128::from(fees.swap_fee_custody_balance)
        + u128::from(side.reserves.base_hlp_backing_inventory)
        + u128::from(side.reserves.quote_hlp_backing_inventory)
        + u128::from(side.reserves.protected_recenter_reserve)
        + u128::from(fees.referral_interest_liability)
        + u128::from(fees.interest_protocol_fee_liability)
        + u128::from(fees.interest_buyback_fee_liability)
        + u128::from(fees.ledger.protocol_pending)
}

#[derive(Default)]
struct Stats {
    ok: BTreeMap<&'static str, u64>,
    rejected: BTreeMap<String, u64>,
    min_slack: [Option<i128>; 2],
    max_slack: [Option<i128>; 2],
    max_hlp_supply: [u64; 2],
    max_debt: [u128; 2],
    steps: u64,
    recovery_bonuses: u64,
    bonus_round_trip_gains: u64,
    max_round_trip_gain_bps: u64,
    min_index_at_broken: Option<u128>,
    broken_sites: BTreeMap<String, u64>,
    max_index: u128,
    residual_quote_mismatches: u64,
}

impl Stats {
    fn merge(&mut self, other: Stats) {
        for (k, v) in other.ok {
            *self.ok.entry(k).or_default() += v;
        }
        for (k, v) in other.rejected {
            *self.rejected.entry(k).or_default() += v;
        }
        for i in 0..2 {
            self.min_slack[i] = match (self.min_slack[i], other.min_slack[i]) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            self.max_slack[i] = match (self.max_slack[i], other.max_slack[i]) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            self.max_hlp_supply[i] = self.max_hlp_supply[i].max(other.max_hlp_supply[i]);
            self.max_debt[i] = self.max_debt[i].max(other.max_debt[i]);
        }
        self.steps += other.steps;
        self.recovery_bonuses += other.recovery_bonuses;
        self.bonus_round_trip_gains += other.bonus_round_trip_gains;
        self.max_round_trip_gain_bps = self.max_round_trip_gain_bps.max(other.max_round_trip_gain_bps);
        self.min_index_at_broken = match (self.min_index_at_broken, other.min_index_at_broken) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        for (k, v) in other.broken_sites {
            *self.broken_sites.entry(k).or_default() += v;
        }
        self.max_index = self.max_index.max(other.max_index);
        self.residual_quote_mismatches += other.residual_quote_mismatches;
    }

    fn report(&self, label: &str) -> String {
        let mut out = format!("{label}: {} steps\n  succeeded:", self.steps);
        for (k, v) in &self.ok {
            out += &format!(" {k}={v}");
        }
        out += "\n  rejected:";
        for (k, v) in &self.rejected {
            out += &format!(" {k}={v}");
        }
        out += &format!(
            "\n  reserve custody slack (vault - required), base: [{:?}, {:?}], quote: [{:?}, {:?}]\n  max hLP supply base/quote: {:?}, max fixed debt base/quote: {:?}\n",
            self.min_slack[0], self.max_slack[0], self.min_slack[1], self.max_slack[1], self.max_hlp_supply, self.max_debt
        );
        out += &format!(
            "  swap legs paying an hLP recovery bonus: {}; profitable round trips (all bonus-explained): {}, max gain {} bps\n",
            self.recovery_bonuses, self.bonus_round_trip_gains, self.max_round_trip_gain_bps
        );
        out += &format!(
            "  highest borrow index reached: {:.3}x; BrokenInvariant sites: {:?}, lowest index at one: {}\n",
            self.max_index as f64 / NAD as f64,
            self.broken_sites,
            self.min_index_at_broken
                .map_or("-".into(), |v| format!("{:.3}x", v as f64 / NAD as f64)),
        );
        if self.residual_quote_mismatches > 0 {
            out += &format!(
                "  leverage closes whose quoted expected_gross_residual != executed residual: {}\n",
                self.residual_quote_mismatches
            );
        }
        out
    }
}

struct World {
    bm: BenchmarkMarket,
    market_key: Pubkey,
    hlp: [BenchmarkHlpOwnedState; 2],
    positions: Vec<BenchmarkBorrowPosition>,
    lp_srlp: [u64; LPS],
    lp_owners: [Pubkey; LPS],
    reserve_vault: [u64; 2],
    collateral_vault: [u64; 2],
    clock: BenchmarkClock,
    unit: u64,
    protocol_fee_bps: u16,
    stats: Stats,
    /// Isolated leverage positions (one owned state per open position).
    lev: [Option<BenchmarkLeverageOwnedState>; LEVERAGE_SLOTS],
    /// Ghost balances of the separate leverage collateral vaults.
    lev_vault: [u64; 2],
}

/// Market profiles: plain CPMM, concentrated curves, dynamic fees,
/// compounding and single-asset fee collection, taken from configurations the
/// existing unit tests use.
const PROFILES: u8 = 6;

fn fuzz_config(profile: u8) -> MarketConfig {
    use crate::constants::MIN_HALF_LIFE_MS;
    use crate::state::{AmmConfig, SWAP_FEE_COLLECT_BASE_ONLY, SWAP_FEE_COLLECT_QUOTE_ONLY};
    let concentrated = |peak, core, fade| AmmConfig {
        peak_amplification_nad: peak,
        core_half_width_bps: core,
        fade_width_bps: fade,
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        ..AmmConfig::default()
    };
    let dynamic = |amm: AmmConfig| AmmConfig {
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        divergence_fee_coefficient_nad: 10 * NAD,
        volatility_fee_coefficient_nad: NAD / 10,
        ..amm
    };
    let (amm, fee_caps) = match profile % PROFILES {
        0 => (AmmConfig::default(), 0),
        1 => (concentrated(4 * NAD, 100, 400), 0),
        2 => (dynamic(concentrated(4 * NAD, 100, 400)), 2_000),
        3 => (
            AmmConfig {
                compounding_fee_bps: 5_000,
                swap_fee_collect_mode: SWAP_FEE_COLLECT_BASE_ONLY,
                ..concentrated(4 * NAD, 100, 400)
            },
            0,
        ),
        4 => (
            AmmConfig {
                compounding_fee_bps: BPS_DENOMINATOR,
                swap_fee_collect_mode: SWAP_FEE_COLLECT_QUOTE_ONLY,
                ..dynamic(concentrated(4 * NAD, 100, 400))
            },
            2_000,
        ),
        _ => (dynamic(concentrated(20 * NAD, 50, 200)), 2_000),
    };
    MarketConfig {
        swap_fee_bps: 30,
        divergence_fee_share_cap_bps: fee_caps,
        volatility_fee_share_cap_bps: fee_caps,
        target_hlp_leverage_bps: 2 * BPS_DENOMINATOR,
        settlement_divergence_bps: BPS_DENOMINATOR,
        ema_half_life_ms: MIN_HALF_LIFE_MS,
        directional_ema_half_life_ms: MIN_HALF_LIFE_MS,
        curve_depth_ema_half_life_ms: MIN_HALF_LIFE_MS,
        max_daily_borrow_bps: crate::state::DEFAULT_DAILY_BORROW_BPS,
        global_health_contribution_cap_bps: 15_000,
        borrow_market_health_floor_bps: BPS_DENOMINATOR,
        amm,
        irm: crate::state::IrmConfig::default(),
        start_time: 0,
    }
}

impl World {
    /// `unit` sets the scale of every amount (initial base liquidity is
    /// `unit`, quote is `price * unit`), so small units exercise rounding.
    fn new(unit: u64, price: u64, protocol_fee_bps: u16, profile: u8) -> World {
        let side = |decimals| MarketSide {
            asset_mint: Pubkey::new_unique(),
            asset_decimals: decimals,
            hlp_mint: Pubkey::new_unique(),
            reserve_vault: Pubkey::new_unique(),
            collateral_vault: Pubkey::new_unique(),
            ..MarketSide::default()
        };
        let lp_owners = [Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique()];
        let market_key = Pubkey::new_unique();
        let clock = BenchmarkClock {
            slot: 1,
            unix_timestamp: 1,
        };
        let mut bm = BenchmarkMarket::initialize_at(
            market_key,
            BenchmarkMarketInit {
                srlp_mint: Pubkey::new_unique(),
                base_side: side(6),
                quote_side: side(6),
                config: fuzz_config(profile),
                base_hlp_srlp_vault: Pubkey::new_unique(),
                quote_hlp_srlp_vault: Pubkey::new_unique(),
                params_hash: [7; 32],
                initial_liquidity_authority: lp_owners[0],
                bootstrap_price_nad: 0,
                launch_fee_progress_offset: 0,
                bump: 255,
            },
            clock,
        )
        .unwrap();
        let seed = bm
            .execute_add_srlp(BenchmarkAddSrlpRequest {
                clock,
                owner: lp_owners[0],
                base_reserve_credit: unit,
                quote_reserve_credit: unit.saturating_mul(price),
                min_srlp_amount: 0,
                global_reduce_only: false,
            })
            .unwrap();
        let hlp_owner = Pubkey::new_unique();
        let hlp = [
            BenchmarkHlpOwnedState::initialize(&bm, MarketAsset::Base, hlp_owner, hlp_owner).unwrap(),
            BenchmarkHlpOwnedState::initialize(&bm, MarketAsset::Quote, hlp_owner, hlp_owner).unwrap(),
        ];
        let positions = (0..POSITIONS)
            .map(|_| {
                BenchmarkBorrowPosition::initialize(Pubkey::new_unique(), market_key, Pubkey::new_unique(), 254)
                    .unwrap()
            })
            .collect();
        let mut lp_srlp = [0; LPS];
        lp_srlp[0] = seed.receipt.srlp_amount;
        assert_eq!(
            seed.receipt.srlp_supply - seed.receipt.srlp_amount,
            crate::constants::MIN_LIQUIDITY + bm.market().tranches.junior_reserve_shares,
            "first deposit: locked shares are MIN_LIQUIDITY plus the junior seed"
        );
        World {
            reserve_vault: [
                seed.cash.base.reserve_vault_credit,
                seed.cash.quote.reserve_vault_credit,
            ],
            collateral_vault: [0, 0],
            bm,
            market_key,
            hlp,
            positions,
            lp_srlp,
            lp_owners,
            clock,
            unit,
            protocol_fee_bps,
            stats: Stats::default(),
            lev: [None, None],
            lev_vault: [0, 0],
        }
    }

    /// Copies the plain fields; owned account states must be forked by the caller.
    fn shallow(&self) -> World {
        World {
            bm: self.bm.try_fork().unwrap(),
            market_key: self.market_key,
            hlp: [self.hlp[0].try_fork().unwrap(), self.hlp[1].try_fork().unwrap()],
            positions: Vec::new(),
            lp_srlp: self.lp_srlp,
            lp_owners: self.lp_owners,
            reserve_vault: self.reserve_vault,
            collateral_vault: self.collateral_vault,
            clock: self.clock,
            unit: self.unit,
            protocol_fee_bps: self.protocol_fee_bps,
            stats: Stats::default(),
            lev: [None, None],
            lev_vault: self.lev_vault,
        }
    }

    /// Caps a user credit so every token in existence (both vaults) stays
    /// below u64::MAX / 2: the fuzzer mints user funds from nothing, but a
    /// real mint's supply is a u64.
    fn fit(&self, i: usize, amount: u64) -> u64 {
        let held = self.reserve_vault[i]
            .saturating_add(self.collateral_vault[i])
            .saturating_add(self.lev_vault[i]);
        amount.min((u64::MAX / 2).saturating_sub(held))
    }

    fn apply_cash(&mut self, cash: &BenchmarkCashFlow, what: &str) {
        for (i, flow) in [cash.base, cash.quote].iter().enumerate() {
            let vault = self.reserve_vault[i];
            self.reserve_vault[i] = vault
                .checked_add(flow.reserve_vault_credit)
                .and_then(|v| v.checked_sub(flow.reserve_vault_debit))
                .unwrap_or_else(|| {
                    panic!(
                        "I2 {what}: reserve vault {i} holds {vault}, credit {}, debit {}: leaves u64 range",
                        flow.reserve_vault_credit, flow.reserve_vault_debit
                    )
                });
            self.collateral_vault[i] = self.collateral_vault[i]
                .checked_add(flow.collateral_vault_credit)
                .and_then(|v| v.checked_sub(flow.collateral_vault_debit))
                .unwrap_or_else(|| panic!("I4 {what}: collateral vault {i} would go negative"));
        }
    }

    fn swap_cash(&mut self, asset_in: MarketAsset, credit: u64, out: u64) {
        let mut cash = BenchmarkCashFlow::default();
        cash.side_mut(asset_in).reserve_vault_credit = credit;
        cash.side_mut(asset_in.opposite()).reserve_vault_debit = out;
        self.apply_cash(&cash, "swap");
    }

    #[allow(clippy::type_complexity)]
    fn snapshot(
        &self,
    ) -> (
        Vec<u8>,
        Vec<Vec<u8>>,
        [u64; 2],
        [u64; 2],
        Vec<Option<BenchmarkLeveragePositionCheckpoint>>,
    ) {
        let mut market = Vec::new();
        self.bm.market().try_serialize(&mut market).unwrap();
        let positions = self
            .positions
            .iter()
            .map(|p| {
                let mut bytes = Vec::new();
                p.position().try_serialize(&mut bytes).unwrap();
                bytes
            })
            .collect();
        let leverage = self
            .lev
            .iter()
            .map(|l| l.as_ref().map(|l| l.checkpoint().position))
            .collect();
        (
            market,
            positions,
            hlp_balances(&self.hlp[0]),
            hlp_balances(&self.hlp[1]),
            leverage,
        )
    }

    fn leverage_policy(&self) -> BenchmarkLeveragePolicy {
        BenchmarkLeveragePolicy {
            protocol_swap_fee_bps: self.protocol_fee_bps,
            protocol_interest_fee_bps: self.protocol_fee_bps,
            protocol_auction_split: ProtocolAuctionSplit::default(),
            max_referral_interest_share_bps: 0,
            global_reduce_only: false,
            collateral_mint_is_leverage_eligible: true,
            launch_same_transaction_guard_satisfied: true,
        }
    }

    /// The token accounts a leverage instruction reads are the real vaults,
    /// which every other operation also moves: load the ghost balances.
    fn leverage_balances(&self) -> BenchmarkLeverageTokenBalances {
        BenchmarkLeverageTokenBalances {
            owner_base_balance: u64::MAX / 4,
            owner_quote_balance: u64::MAX / 4,
            base_reserve_vault_balance: self.reserve_vault[0],
            quote_reserve_vault_balance: self.reserve_vault[1],
            base_leverage_collateral_vault_balance: self.lev_vault[0],
            quote_leverage_collateral_vault_balance: self.lev_vault[1],
        }
    }

    /// Leverage cash: reserve flows hit the reserve vaults, collateral flows
    /// hit the separate leverage collateral vaults.
    fn apply_leverage_cash(&mut self, cash: &BenchmarkCashFlow, what: &str) {
        for (i, flow) in [cash.base, cash.quote].iter().enumerate() {
            self.reserve_vault[i] = self.reserve_vault[i]
                .checked_add(flow.reserve_vault_credit)
                .and_then(|v| v.checked_sub(flow.reserve_vault_debit))
                .unwrap_or_else(|| panic!("I2 {what}: reserve vault {i} leaves u64 range"));
            self.lev_vault[i] = self.lev_vault[i]
                .checked_add(flow.collateral_vault_credit)
                .and_then(|v| v.checked_sub(flow.collateral_vault_debit))
                .unwrap_or_else(|| panic!("I9 {what}: leverage collateral vault {i} would go negative"));
        }
    }

    /// I9: the benchmark's own token bookkeeping agrees with the cash flow.
    fn check_leverage_balances(&self, state: &BenchmarkLeverageOwnedState, what: &str) {
        let b = state.token_balances;
        assert_eq!(
            [b.base_reserve_vault_balance, b.quote_reserve_vault_balance],
            self.reserve_vault,
            "I9 {what}: reserve vault balances disagree with the reported cash flow"
        );
        assert_eq!(
            [
                b.base_leverage_collateral_vault_balance,
                b.quote_leverage_collateral_vault_balance
            ],
            self.lev_vault,
            "I9 {what}: leverage collateral vault balances disagree with the reported cash flow"
        );
    }

    fn leverage_open(&mut self, slot: usize, debt: MarketAsset, permille: u16, multiplier_bps: u64) -> Result<()> {
        if self.lev[slot].is_some() {
            return Ok(());
        }
        let d = idx(debt);
        let margin = self.fit(
            d,
            scale(self.bm.market().side(debt).reserves.cash_reserve / 50, permille).max(1),
        );
        if margin == 0 {
            return Ok(());
        }
        let owner = Pubkey::new_unique();
        let mut state = BenchmarkLeverageOwnedState::initialize_for_open(
            &self.bm,
            owner,
            owner,
            Pubkey::new_unique(),
            self.leverage_balances(),
            None,
        )?;
        let policy = self.leverage_policy();
        let (base, quote) = self.hlp.split_at_mut(1);
        let prepared = self.bm.prepare_leverage_open(
            &state,
            &base[0],
            &quote[0],
            BenchmarkPrepareLeverageOpenRequest {
                clock: self.clock,
                debt_asset: debt,
                margin_transfer: BenchmarkTokenTransferOutcome {
                    source_debit: margin,
                    destination_credit: margin,
                },
                multiplier_bps,
                min_collateral_out: 0,
                limit_price_nad: 0,
                requested_referrer: None,
                policy,
            },
        )?;
        let collateral = prepared.quote().swap.amount_out;
        let execution = self.bm.execute_prepared_leverage_open(
            &mut state,
            &mut base[0],
            &mut quote[0],
            prepared,
            BenchmarkExecuteLeverageOpenRequest {
                collateral_transfer: BenchmarkTokenTransferOutcome {
                    source_debit: collateral,
                    destination_credit: collateral,
                },
            },
        )?;
        self.apply_leverage_cash(&execution.market.cash, "leverage_open");
        self.check_leverage_balances(&state, "leverage_open");
        self.lev[slot] = Some(state);
        Ok(())
    }

    fn leverage_close(&mut self, slot: usize) -> Result<()> {
        let Some(mut state) = self.lev[slot].take() else {
            return Ok(());
        };
        let result = self.leverage_close_inner(&mut state);
        if state.position_exists {
            self.lev[slot] = Some(state);
        }
        result
    }

    fn leverage_close_inner(&mut self, state: &mut BenchmarkLeverageOwnedState) -> Result<()> {
        state.token_balances = BenchmarkLeverageTokenBalances {
            owner_base_balance: state.token_balances.owner_base_balance,
            owner_quote_balance: state.token_balances.owner_quote_balance,
            ..self.leverage_balances()
        };
        let collateral = state.position.collateral_amount;
        let collateral_asset = state.position.collateral_asset()?;
        let policy = self.leverage_policy();
        let (base, quote) = self.hlp.split_at_mut(1);
        let prepared = self.bm.prepare_leverage_close(
            state,
            &base[0],
            &quote[0],
            BenchmarkPrepareLeverageCloseRequest {
                clock: self.clock,
                collateral_transfer: BenchmarkTokenTransferOutcome {
                    source_debit: collateral,
                    destination_credit: collateral,
                },
                min_residual_out: 0,
                policy,
            },
        )?;
        // The residual is only known by running the native close; replay it
        // on copies exactly as the benchmark's own tests do.
        let close_quote = prepared.quote();
        let mut market = clone_market(&prepared.common.prepared_market)?;
        let mut position = clone_leverage_position(&state.position)?;
        let native = *market.close_leverage(
            &mut position,
            0,
            prepared.common.prepared_swap.clone(),
            full_leverage_swap_fee_credit(close_quote.swap)?,
            self.protocol_fee_bps,
            ProtocolAuctionSplit::default(),
            self.clock.slot,
            self.bm.mint_transfer_fee(collateral_asset).exit(),
        )?;
        if close_quote.expected_gross_residual != native.residual {
            self.stats.residual_quote_mismatches += 1;
        }
        let execution = self.bm.execute_prepared_leverage_close(
            state,
            &mut base[0],
            &mut quote[0],
            prepared,
            BenchmarkExecuteLeverageCloseRequest {
                residual_transfer: BenchmarkTokenTransferOutcome {
                    source_debit: native.residual,
                    destination_credit: native.residual,
                },
            },
        )?;
        self.apply_leverage_cash(&execution.market.cash, "leverage_close");
        self.check_leverage_balances(state, "leverage_close");
        Ok(())
    }

    /// Returns `(amount_out, recovery_bonus)`; `amount_out` already
    /// includes the hLP recovery bonus paid out of stressed hLP equity.
    fn swap(&mut self, asset_in: MarketAsset, credit: u64) -> Result<(u64, u64)> {
        let (base, quote) = self.hlp.split_at_mut(1);
        let execution = self.bm.execute_swap_with_hlp(
            &mut base[0],
            &mut quote[0],
            BenchmarkHlpAwareSwapRequest {
                swap: BenchmarkSwapRequest {
                    asset_in,
                    reserve_credit: credit,
                    protocol_fee_bps: self.protocol_fee_bps,
                    protocol_auction_split: ProtocolAuctionSplit::default(),
                },
                protocol_auction_split: ProtocolAuctionSplit::default(),
            },
        )?;
        let out = execution.swap.quote.amount_out;
        let bonus = execution.swap.quote.recovery.bonus_output;
        self.swap_cash(asset_in, credit, out);
        if bonus > 0 {
            self.stats.recovery_bonuses += 1;
        }
        Ok((out, bonus))
    }

    fn add_srlp(&mut self, lp: usize, base_credit: u64) -> Result<(u64, u64, u64)> {
        let m = self.bm.market();
        // Offer quote at the live reserve ratio plus headroom; the market
        // takes the proportional part and reports the exact credits.
        let quote = (u128::from(base_credit) * m.quote_side.reserves.live_reserve
            / m.base_side.reserves.live_reserve.max(1))
        .saturating_mul(2)
        .saturating_add(2)
        .min(u64::MAX as u128) as u64;
        let (base_credit, quote) = (self.fit(0, base_credit), self.fit(1, quote));
        let execution = self.bm.execute_add_srlp(BenchmarkAddSrlpRequest {
            clock: self.clock,
            owner: self.lp_owners[lp],
            base_reserve_credit: base_credit,
            quote_reserve_credit: quote,
            min_srlp_amount: 0,
            global_reduce_only: false,
        })?;
        self.apply_cash(&execution.cash, "add_srlp");
        self.lp_srlp[lp] += execution.receipt.srlp_amount;
        Ok((
            execution.receipt.srlp_amount,
            execution.receipt.base_reserve_amount,
            execution.receipt.quote_reserve_amount,
        ))
    }

    fn remove_srlp(&mut self, lp: usize, amount: u64) -> Result<(u64, u64)> {
        let execution = self.bm.execute_remove_srlp(BenchmarkRemoveSrlpRequest {
            clock: self.clock,
            srlp_amount: amount,
            owner_srlp_balance_before: self.lp_srlp[lp],
            base_recipient_credit: 0,
            quote_recipient_credit: 0,
            min_base_recipient_credit: 0,
            min_quote_recipient_credit: 0,
        })?;
        self.apply_cash(&execution.cash, "remove_srlp");
        self.lp_srlp[lp] -= execution.receipt.srlp_amount;
        Ok((
            execution.receipt.base_reserve_amount,
            execution.receipt.quote_reserve_amount,
        ))
    }

    fn run(&mut self, op: Op) {
        let before = self.snapshot();
        let ghost_before = (self.reserve_vault, self.collateral_vault, self.lp_srlp, self.lev_vault);
        let result = self.dispatch(op);
        match result {
            Ok(()) => {
                *self.stats.ok.entry(op_name(&op)).or_default() += 1;
            }
            Err(error) => {
                let name = error_name(&error);
                // I6: a rejected operation commits nothing.
                assert!(
                    self.snapshot() == before,
                    "I6 {op:?}: rejected with {name} but state changed"
                );
                assert_eq!(
                    (self.reserve_vault, self.collateral_vault, self.lp_srlp, self.lev_vault),
                    ghost_before,
                    "I6 {op:?}: ghost state changed on rejection"
                );
                // I8: user operations must never trip the program's own invariant.
                // DUSK_FUZZ_CENSUS=1 counts these instead of stopping, and
                // records the borrow index at which they start.
                if name == "BrokenInvariant" {
                    let m = self.bm.market();
                    let index = m.debt.base_borrow_index_nad.max(m.debt.quote_borrow_index_nad);
                    self.stats.min_index_at_broken =
                        Some(self.stats.min_index_at_broken.map_or(index, |v| v.min(index)));
                    let origin = match &error {
                        anchor_lang::error::Error::AnchorError(e) => match &e.error_origin {
                            Some(anchor_lang::error::ErrorOrigin::Source(src)) => {
                                format!("{}:{}", src.filename.rsplit('/').next().unwrap_or(""), src.line)
                            }
                            _ => "?".into(),
                        },
                        _ => "?".into(),
                    };
                    *self.stats.broken_sites.entry(origin).or_default() += 1;
                    assert!(census(), "I8 {op:?}: rejected with BrokenInvariant: {error:?}");
                }
                *self
                    .stats
                    .rejected
                    .entry(format!("{}:{}", op_name(&op), name))
                    .or_default() += 1;
            }
        }
        self.stats.steps += 1;
        self.check(&op);
    }

    fn dispatch(&mut self, op: Op) -> Result<()> {
        match op {
            Op::Advance { slots } => {
                let next = BenchmarkClock {
                    slot: self.clock.slot + u64::from(slots),
                    unix_timestamp: self.clock.unix_timestamp + i64::from(slots) * 2 / 5,
                };
                self.bm.advance_to(next)?;
                self.clock = next;
                Ok(())
            }
            Op::Swap { base_in, permille } => {
                let a = asset(base_in);
                let cash = self.bm.market().side(a).reserves.cash_reserve;
                let credit = self.fit(idx(a), scale(cash / 10, permille).max(1));
                if credit == 0 {
                    return Ok(());
                }
                self.swap(a, credit).map(|_| ())
            }
            Op::SwapRoundTrip { base_in, permille } => {
                // Both legs commit together or not at all.
                let a = asset(base_in);
                let cash = self.bm.market().side(a).reserves.cash_reserve;
                let credit = self.fit(idx(a), scale(cash / 10, permille).max(1));
                if credit == 0 {
                    return Ok(());
                }
                let saved = (
                    self.bm.try_fork()?,
                    self.hlp[0].try_fork()?,
                    self.hlp[1].try_fork()?,
                    self.reserve_vault,
                );
                let attempt = (|| -> Result<(u64, u64, u64, u64)> {
                    let (out, bonus_out) = self.swap(a, credit)?;
                    if out == 0 {
                        return Ok((0, 0, 0, 0));
                    }
                    let (back, bonus_back) = self.swap(a.opposite(), out)?;
                    Ok((out, bonus_out, back, bonus_back))
                })();
                match attempt {
                    Ok((out, bonus_out, back, bonus_back)) => {
                        // I7: a same-slot round trip cannot gain, except by
                        // the hLP recovery bonus (CONCENTRATION.md): a stressed
                        // hLP pays swaps that supply its borrowed asset. Selling
                        // less never gets a worse average price, so without
                        // the first-leg bonus the return would be at least
                        // back * (out - bonus_out) / out; that must not gain.
                        let explained = (u128::from(back) * u128::from(bonus_out)).div_ceil(u128::from(out.max(1)))
                            + u128::from(bonus_back);
                        assert!(
                            u128::from(back) <= u128::from(credit) + explained + 1,
                            "I7 swap round trip {a:?}: put in {credit}, got back {back} \
                             (out {out}, bonus legs {bonus_out}/{bonus_back}, bonus explains {explained})"
                        );
                        if back > credit {
                            let gain_bps = u128::from(back - credit) * 10_000 / u128::from(credit);
                            self.stats.max_round_trip_gain_bps =
                                self.stats.max_round_trip_gain_bps.max(gain_bps as u64);
                            self.stats.bonus_round_trip_gains += 1;
                        }
                        Ok(())
                    }
                    Err(error) => {
                        (self.bm, self.hlp[0], self.hlp[1], self.reserve_vault) = saved;
                        Err(error)
                    }
                }
            }
            Op::AddSrlp { lp, permille } => {
                let credit = scale(self.unit / 5, permille).max(1);
                self.add_srlp(lp as usize, credit).map(|_| ())
            }
            Op::RemoveSrlp { lp, permille } => {
                let lp = lp as usize;
                let amount = scale(self.lp_srlp[lp], permille);
                if amount == 0 {
                    return Ok(());
                }
                self.remove_srlp(lp, amount).map(|_| ())
            }
            Op::LpRoundTrip { permille } => {
                // LP index 2 is reserved for round trips so it holds nothing.
                let lp = LPS - 1;
                let held = self.lp_srlp[lp];
                let credit = scale(self.unit / 5, permille).max(1);
                let saved = (self.bm.try_fork()?, self.reserve_vault, self.lp_srlp);
                let attempt = (|| -> Result<(u64, u64, u64, u64)> {
                    let (minted, base_in, quote_in) = self.add_srlp(lp, credit)?;
                    let (base_out, quote_out) = self.remove_srlp(lp, minted)?;
                    Ok((base_in, quote_in, base_out, quote_out))
                })();
                match attempt {
                    Ok((base_in, quote_in, base_out, quote_out)) => {
                        assert!(
                            base_out <= base_in && quote_out <= quote_in,
                            "I7 srLP round trip: in ({base_in}, {quote_in}) out ({base_out}, {quote_out})"
                        );
                        assert_eq!(self.lp_srlp[lp], held);
                        Ok(())
                    }
                    Err(error) => {
                        (self.bm, self.reserve_vault, self.lp_srlp) = saved;
                        Err(error)
                    }
                }
            }
            Op::Deposit { pos, base, permille } => {
                let a = asset(base);
                let amount = self.fit(idx(asset(base)), scale(self.unit / 2, permille).max(1));
                if amount == 0 {
                    return Ok(());
                }
                let execution = self.bm.execute_deposit_collateral(
                    &mut self.positions[pos as usize],
                    BenchmarkDepositCollateralRequest {
                        clock: self.clock,
                        collateral_asset: a,
                        collateral_credit: amount,
                    },
                )?;
                self.apply_cash(&execution.market.cash, "deposit");
                Ok(())
            }
            Op::Withdraw { pos, base, permille } => {
                let a = asset(base);
                let p = self.positions[pos as usize].checkpoint(&self.bm)?;
                let held = if base { p.base_collateral } else { p.quote_collateral };
                let amount = scale(held, permille);
                if amount == 0 {
                    return Ok(());
                }
                let execution = self.bm.execute_withdraw_collateral(
                    &mut self.positions[pos as usize],
                    BenchmarkWithdrawCollateralRequest {
                        clock: self.clock,
                        collateral_asset: a,
                        collateral_debit: amount,
                        collateral_vault_balance_before: self.collateral_vault[idx(a)],
                        recipient_credit: amount,
                        min_recipient_credit: 0,
                        min_liquidation_cf_bps: 0,
                        global_reduce_only: false,
                    },
                )?;
                self.apply_cash(&execution.market.cash, "withdraw");
                Ok(())
            }
            Op::Borrow { pos, base, permille } => {
                let a = asset(base);
                let capacity =
                    self.bm
                        .preview_existing_borrow_capacity(&self.positions[pos as usize], a, self.clock, false)?;
                let amount = scale(capacity.actionable_max_additional, permille);
                if amount == 0 {
                    return Ok(());
                }
                let execution = self.bm.execute_borrow(
                    &mut self.positions[pos as usize],
                    BenchmarkBorrowRequest {
                        clock: self.clock,
                        debt_asset: a,
                        borrow_amount: amount,
                        recipient_credit: amount,
                        min_recipient_credit: 0,
                        min_liquidation_cf_bps: 0,
                        global_reduce_only: false,
                        referral_partner: Pubkey::default(),
                        referral_interest_share_bps: 0,
                        referral_interest_share_cap_bps: 0,
                    },
                )?;
                self.apply_cash(&execution.market.cash, "borrow");
                Ok(())
            }
            Op::Repay { pos, base, permille } => {
                let a = asset(base);
                let p = self.positions[pos as usize].checkpoint(&self.bm)?;
                let debt = if base { p.fixed_base_debt } else { p.fixed_quote_debt };
                if debt == 0 {
                    return Ok(());
                }
                let max_repay_credit = if permille >= 900 {
                    u64::MAX
                } else {
                    (debt * u128::from(permille) / 1000).max(1).min(u64::MAX as u128) as u64
                };
                let execution = self.bm.execute_repay(
                    &mut self.positions[pos as usize],
                    None,
                    BenchmarkRepayRequest {
                        clock: self.clock,
                        max_repay_credit,
                        protocol_auction_split: ProtocolAuctionSplit::default(),
                        referral_interest_amount: 0,
                        debt_asset: a,
                    },
                )?;
                self.apply_cash(&execution.market.cash, "repay");
                Ok(())
            }
            Op::LeverageOpen {
                slot,
                base_debt,
                permille,
                mult,
            } => self.leverage_open(
                slot as usize,
                asset(base_debt),
                permille,
                MULTIPLIERS_BPS[mult as usize % 4],
            ),
            Op::LeverageClose { slot } => self.leverage_close(slot as usize),
            Op::HlpEnter { base, permille } => {
                let t = idx(asset(base));
                let amount = self.fit(t, scale(self.unit / 5, permille).max(1));
                if amount == 0 {
                    return Ok(());
                }
                let (first, second) = self.hlp.split_at_mut(1);
                let (target, counterpart) = if t == 0 {
                    (&mut first[0], &mut second[0])
                } else {
                    (&mut second[0], &mut first[0])
                };
                let execution = self.bm.execute_hlp_entry(
                    target,
                    counterpart,
                    BenchmarkHlpEntryRequest {
                        clock: self.clock,
                        funding: BenchmarkHlpFundingSettlement::default(),
                        target_transfer: BenchmarkTokenTransferOutcome {
                            source_debit: amount,
                            destination_credit: amount,
                        },
                        min_hlp_amount: 0,
                        global_reduce_only: false,
                    },
                )?;
                self.apply_cash(&execution.market.cash, "hlp_enter");
                Ok(())
            }
            Op::HlpExit { base, permille } => {
                let t = idx(asset(base));
                let held = self.hlp[t].holder_hlp_token_balance();
                let burn = scale(held, permille);
                if burn == 0 {
                    return Ok(());
                }
                let preview = self.bm.preview_hlp_withdrawal(&self.hlp[t], self.clock, burn)?;
                let execution = self.bm.execute_hlp_withdraw(
                    &mut self.hlp[t],
                    BenchmarkHlpWithdrawRequest {
                        clock: self.clock,
                        hlp_amount: burn,
                        target_transfer: BenchmarkTokenTransferOutcome {
                            source_debit: preview.target_amount_out,
                            destination_credit: preview.target_amount_out,
                        },
                        min_target_recipient_credit: 0,
                        protocol_auction_split: ProtocolAuctionSplit::default(),
                    },
                )?;
                self.apply_cash(&execution.market.cash, "hlp_exit");
                Ok(())
            }
        }
    }

    fn check(&mut self, op: &Op) {
        let m = self.bm.market();
        // I1
        if let Err(error) = m.assert_market_invariants() {
            panic!(
                "I1 after {op:?}: assert_market_invariants failed: {}",
                error_name(&error)
            );
        }
        // I2
        for (i, side) in [&m.base_side, &m.quote_side].into_iter().enumerate() {
            let required = required_reserve_custody(side);
            let slack = i128::from(self.reserve_vault[i]) - required as i128;
            assert!(
                slack >= 0,
                "I2 after {op:?}: reserve vault {i} holds {} but custody requires {required}",
                self.reserve_vault[i]
            );
            let s = &mut self.stats;
            s.min_slack[i] = Some(s.min_slack[i].map_or(slack, |v| v.min(slack)));
            s.max_slack[i] = Some(s.max_slack[i].map_or(slack, |v| v.max(slack)));
        }
        // I3: the first deposit locks MIN_LIQUIDITY and seeds the junior
        // tranche; compounding and loss absorption then move junior shares.
        let holders: u64 = self.lp_srlp.iter().sum();
        assert_eq!(
            u128::from(m.base_side.shares.srlp_supply),
            u128::from(crate::constants::MIN_LIQUIDITY)
                + u128::from(m.tranches.junior_reserve_shares)
                + u128::from(holders)
                + u128::from(m.base_hlp_vault.srlp_shares)
                + u128::from(m.quote_hlp_vault.srlp_shares),
            "I3 after {op:?}: srLP supply != locked + holders + hLP vault shares"
        );
        // I4, I5
        let mut collateral = [0_u64; 2];
        let mut shares = [0_u128; 2];
        let mut debt = [0_u128; 2];
        for p in &self.positions {
            let c = p.checkpoint(&self.bm).unwrap();
            collateral[0] += c.base_collateral;
            collateral[1] += c.quote_collateral;
            shares[0] += c.fixed_base_shares;
            shares[1] += c.fixed_quote_shares;
            debt[0] += c.fixed_base_debt;
            debt[1] += c.fixed_quote_debt;
        }
        assert_eq!(
            collateral, self.collateral_vault,
            "I4 after {op:?}: collateral vaults != position collateral"
        );
        assert_eq!(
            shares,
            [m.debt.fixed_base_shares, m.debt.fixed_quote_shares],
            "I5 after {op:?}: market debt shares != position debt shares"
        );
        // I9: leverage collateral vaults hold exactly the market's leverage
        // collateral, which is the sum over open positions; isolated debt
        // shares are the sum of position debt shares.
        let mut lev_collateral = [0_u64; 2];
        let mut lev_shares = [0_u128; 2];
        for state in self.lev.iter().flatten() {
            let p = state.position().expect("an occupied slot holds an open position");
            let c = idx(p.collateral_asset().unwrap());
            lev_collateral[c] += p.collateral_amount;
            lev_shares[1 - c] += p.debt_shares;
        }
        assert_eq!(
            [m.debt.leverage_base_collateral, m.debt.leverage_quote_collateral],
            lev_collateral,
            "I9 after {op:?}: market leverage collateral != sum of open positions"
        );
        assert_eq!(
            self.lev_vault, lev_collateral,
            "I9 after {op:?}: leverage vaults != position collateral"
        );
        assert_eq!(
            [m.debt.isolated_base_shares, m.debt.isolated_quote_shares],
            lev_shares,
            "I9 after {op:?}: isolated debt shares != sum of leverage positions"
        );
        self.stats.max_hlp_supply[0] = self.stats.max_hlp_supply[0].max(m.base_hlp_vault.hlp_supply);
        self.stats.max_hlp_supply[1] = self.stats.max_hlp_supply[1].max(m.quote_hlp_vault.hlp_supply);
        self.stats.max_debt[0] = self.stats.max_debt[0].max(debt[0]);
        self.stats.max_debt[1] = self.stats.max_debt[1].max(debt[1]);
        self.stats.max_index = self
            .stats
            .max_index
            .max(m.debt.base_borrow_index_nad.max(m.debt.quote_borrow_index_nad));
        let _ = self.market_key;
    }
}

fn hlp_balances(state: &BenchmarkHlpOwnedState) -> [u64; 2] {
    let c = state.checkpoint();
    [c.holder_hlp_token_balance, c.hlp_vault_srlp_balance]
}

fn census() -> bool {
    std::env::var("DUSK_FUZZ_CENSUS").is_ok_and(|v| v == "1")
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn units() -> impl Strategy<Value = u64> {
    prop_oneof![
        10_000_u64..1_000_000,
        1_000_000_u64..10_000_000_000,
        10_000_000_000_u64..1_000_000_000_000_000
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: env_u64("DUSK_FUZZ_CASES", 48) as u32,
        max_shrink_iters: 2_000,
        failure_persistence: None,
        .. ProptestConfig::default()
    })]

    /// Short random sequences; on failure proptest shrinks to a minimal one.
    #[test]
    fn stateful_invariants_hold_on_random_sequences(
        unit in units(),
        price in prop_oneof![Just(1_u64), Just(2), 3_u64..5_000],
        protocol_fee_bps in prop_oneof![Just(0_u16), Just(2_000)],
        profile in 0_u8..PROFILES,
        ops in proptest::collection::vec(op_strategy(), 1..48),
    ) {
        let mut world = World::new(unit, price, protocol_fee_bps, profile);
        for op in ops {
            world.run(op);
        }
    }
}

/// Long random walks from fixed seeds, reaching deeper states than the short
/// proptest sequences. Prints coverage so a quiet pass is distinguishable from
/// a run where every operation was rejected.
#[test]
fn stateful_invariants_hold_on_long_random_walks() {
    let seeds = env_u64("DUSK_FUZZ_SEEDS", 8);
    let steps = env_u64("DUSK_FUZZ_STEPS", 400);
    let mut per_profile: Vec<Stats> = (0..PROFILES).map(|_| Stats::default()).collect();
    for seed in 0..seeds {
        let mut rng = StdRng::seed_from_u64(0xD05C + seed);
        let unit = match seed % 3 {
            0 => rng.gen_range(10_000..1_000_000),
            1 => rng.gen_range(1_000_000..10_000_000_000),
            _ => rng.gen_range(10_000_000_000..1_000_000_000_000_000),
        };
        let price = rng.gen_range(1..5_000);
        let profile = (seed % u64::from(PROFILES)) as u8;
        let mut world = World::new(unit, price, if seed % 2 == 0 { 0 } else { 2_000 }, profile);
        for step in 0..steps {
            let op = random_op(&mut rng);
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| world.run(op)));
            if let Err(panic) = outcome {
                eprintln!(
                    "seed {seed} (profile {profile}, unit {unit}, price {price}) failed at step {step} on {op:?}"
                );
                std::panic::resume_unwind(panic);
            }
        }
        per_profile[profile as usize].merge(std::mem::take(&mut world.stats));
    }
    for (profile, stats) in per_profile.into_iter().enumerate() {
        if stats.steps > 0 {
            eprintln!("{}", stats.report(&format!("long random walks, profile {profile}")));
        }
    }
}

/// Replays a long-walk seed up to a step and traces one swap round trip
/// (the default reproduces a round trip that gains through the hLP recovery
/// bonus). `DUSK_TRACE_SEED`, `DUSK_TRACE_STEP`; run with `--ignored`.
#[test]
#[ignore]
fn trace_round_trip() {
    let seed = env_u64("DUSK_TRACE_SEED", 0);
    let stop = env_u64("DUSK_TRACE_STEP", 1511);
    let (mut world, mut rng) = replay(seed, stop);
    let op = random_core_op(&mut rng);
    eprintln!("op at {stop}: {op:?}");
    let Op::SwapRoundTrip { base_in, permille } = op else {
        panic!("not a round trip")
    };
    let a = asset(base_in);
    let dump = |w: &World, tag: &str| {
        let m = w.bm.market();
        for (name, s) in [("base", &m.base_side), ("quote", &m.quote_side)] {
            eprintln!(
                "  [{tag}] {name}: live {} cash {} hlp_inv b/q {}/{} swap_fee_custody {} protected {}",
                s.reserves.live_reserve,
                s.reserves.cash_reserve,
                s.reserves.base_hlp_backing_inventory,
                s.reserves.quote_hlp_backing_inventory,
                s.fees.swap_fee_custody_balance,
                s.reserves.protected_recenter_reserve,
            );
        }
        eprintln!(
            "  [{tag}] debt fixed b/q shares {}/{} isolated b/q {}/{} hlp srlp b/q {}/{} vault {:?}",
            m.debt.fixed_base_shares,
            m.debt.fixed_quote_shares,
            m.debt.isolated_base_shares,
            m.debt.isolated_quote_shares,
            w.hlp[0].hlp_vault_srlp_balance,
            w.hlp[1].hlp_vault_srlp_balance,
            w.reserve_vault,
        );
    };
    let cash = world.bm.market().side(a).reserves.cash_reserve;
    let credit = scale(cash / 10, permille).max(1);
    dump(&world, "before");
    for (leg, (asset_in, amount)) in [(a, credit)].into_iter().enumerate() {
        let _ = leg;
        let (b, q) = world.hlp.split_at_mut(1);
        let ex = world
            .bm
            .execute_swap_with_hlp(
                &mut b[0],
                &mut q[0],
                BenchmarkHlpAwareSwapRequest {
                    swap: BenchmarkSwapRequest {
                        asset_in,
                        reserve_credit: amount,
                        protocol_fee_bps: world.protocol_fee_bps,
                        protocol_auction_split: ProtocolAuctionSplit::default(),
                    },
                    protocol_auction_split: ProtocolAuctionSplit::default(),
                },
            )
            .unwrap();
        eprintln!("leg1 {asset_in:?} in {amount}: quote {:#?}", ex.swap.quote);
        eprintln!(
            "leg1 base_rebalance {:#?}\nleg1 quote_rebalance {:#?}",
            ex.swap.base_rebalance, ex.swap.quote_rebalance
        );
        world.swap_cash(asset_in, amount, ex.swap.quote.amount_out);
        dump(&world, "after leg1");
        let out = ex.swap.quote.amount_out;
        let (b, q) = world.hlp.split_at_mut(1);
        let ex2 = world
            .bm
            .execute_swap_with_hlp(
                &mut b[0],
                &mut q[0],
                BenchmarkHlpAwareSwapRequest {
                    swap: BenchmarkSwapRequest {
                        asset_in: asset_in.opposite(),
                        reserve_credit: out,
                        protocol_fee_bps: world.protocol_fee_bps,
                        protocol_auction_split: ProtocolAuctionSplit::default(),
                    },
                    protocol_auction_split: ProtocolAuctionSplit::default(),
                },
            )
            .unwrap();
        eprintln!("leg2 in {out}: quote {:#?}", ex2.swap.quote);
        eprintln!(
            "leg2 base_rebalance {:#?}\nleg2 quote_rebalance {:#?}",
            ex2.swap.base_rebalance, ex2.swap.quote_rebalance
        );
        world.swap_cash(asset_in.opposite(), out, ex2.swap.quote.amount_out);
        dump(&world, "after leg2");
        eprintln!("round trip: put in {amount}, got back {}", ex2.swap.quote.amount_out);
    }
}

fn replay(seed: u64, stop: u64) -> (World, StdRng) {
    let mut rng = StdRng::seed_from_u64(0xD05C + seed);
    let unit = match seed % 3 {
        0 => rng.gen_range(10_000..1_000_000),
        1 => rng.gen_range(1_000_000..10_000_000_000),
        _ => rng.gen_range(10_000_000_000..1_000_000_000_000_000),
    };
    let price = rng.gen_range(1..5_000);
    let profile = (seed % u64::from(PROFILES)) as u8;
    let mut world = World::new(unit, price, if seed % 2 == 0 { 0 } else { 2_000 }, profile);
    for _ in 0..stop {
        let op = random_core_op(&mut rng);
        world.run(op);
    }
    (world, rng)
}

/// FINDING (fails today): once the borrow index of an hLP's debt asset
/// passes 3x, `canonical_debt_for_proportional_claim_with_carry`
/// (hlp/engine.rs) can find no debt-share count within its one-atom
/// tolerance, because one share is then worth more than three atoms and the
/// claim error steps over the [-1, 1] window. It returns `BrokenInvariant`,
/// so ordinary swaps and hLP entries revert; indices only grow, so the
/// fraction of reverting swaps only grows. Replays fuzz seed 0 to step 1846
/// (borrow index 4.6x) and probes 14 swaps. Run with `--ignored`.
#[test]
#[ignore]
fn repro_swaps_revert_with_broken_invariant_at_high_borrow_index() {
    let seed = env_u64("DUSK_TRACE_SEED", 0);
    let stop = env_u64("DUSK_TRACE_STEP", 1846);
    let (world, mut rng) = replay(seed, stop);
    let op = random_core_op(&mut rng);
    let m = world.bm.market();
    eprintln!("op at {stop}: {op:?}, slot {}", world.clock.slot);
    eprintln!(
        "borrow index base/quote: {:.6}/{:.6} NAD",
        m.debt.base_borrow_index_nad as f64 / NAD as f64,
        m.debt.quote_borrow_index_nad as f64 / NAD as f64
    );
    eprintln!("srlp supply {}", m.base_side.shares.srlp_supply);
    for (name, v) in [("base hLP", &m.base_hlp_vault), ("quote hLP", &m.quote_hlp_vault)] {
        eprintln!(
            "{name}: srlp_shares {} hlp_supply {} debt_shares {} debt_principal {} base_live {} quote_live {} share of supply {:.4}",
            v.srlp_shares,
            v.hlp_supply,
            v.debt_shares,
            v.debt_principal,
            v.base_hlp_live_reserve,
            v.quote_hlp_live_reserve,
            v.srlp_shares as f64 / m.base_side.shares.srlp_supply.max(1) as f64,
        );
    }
    for (name, s) in [("base", &m.base_side), ("quote", &m.quote_side)] {
        eprintln!(
            "{name}: live {} cash {}",
            s.reserves.live_reserve, s.reserves.cash_reserve
        );
    }
    // Probe: which swaps does the market accept now, and some slots later?
    let mut total_broken = 0;
    for later in [0_u64, 1, 1000] {
        let mut accepted = 0;
        let mut broken = 0;
        let mut other = BTreeMap::<String, u32>::new();
        for base_in in [true, false] {
            for permille in [1_u16, 3, 10, 30, 100, 300, 1000] {
                let mut w = world.shallow();
                if later > 0 {
                    w.dispatch(Op::Advance { slots: later as u32 }).unwrap();
                }
                let a = asset(base_in);
                let cash = w.bm.market().side(a).reserves.cash_reserve;
                let credit = scale(cash / 10, permille).max(1);
                match w.swap(a, credit) {
                    Ok(_) => accepted += 1,
                    Err(e) if error_name(&e) == "BrokenInvariant" => broken += 1,
                    Err(e) => *other.entry(error_name(&e)).or_default() += 1,
                }
            }
        }
        eprintln!("+{later} slots: 14 probe swaps: {accepted} accepted, {broken} BrokenInvariant, other {other:?}");
        total_broken += broken;
    }
    assert_eq!(total_broken, 0, "ordinary swaps rejected with BrokenInvariant");
}
