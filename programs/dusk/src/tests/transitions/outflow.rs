use super::*;
use crate::{
    constants::TARGET_MS_PER_SLOT,
    instructions::{guard_role, guarded_flag},
    state::{FutarchyAuthority, DEFAULT_OUTFLOW_CAP_BPS},
};

const HOUR: u64 = 3_600_000 / TARGET_MS_PER_SLOT;
const R: usize = 0;
const C: usize = 1;
const L: usize = 2;
const BASE: usize = 0;
const QUOTE: usize = 1;

/// One market with `[side][reserve, collateral, leverage]` vault balances,
/// replayed through the breaker as instructions would be.
struct Fixture {
    market: Market,
    vaults: [[u64; 3]; 2],
    slot: u64,
}

fn balances(vaults: [[u64; 3]; 2]) -> CustodyBalances {
    let mut b = CustodyBalances::default();
    for side in 0..2 {
        for vault in 0..3 {
            b.amounts[side][vault] = Some(vaults[side][vault]);
        }
    }
    b
}

impl Fixture {
    /// Balances stand for a slot boundary so both floors are set. No price is
    /// set: the breaker reads none.
    fn new(vaults: [[u64; 3]; 2]) -> Self {
        let mut market = Market::current_layout();
        market.base_side.asset_decimals = 6;
        market.quote_side.asset_decimals = 6;
        market.outflow.cap_bps = DEFAULT_OUTFLOW_CAP_BPS;
        let mut fixture = Self { market, vaults, slot: 10 };
        fixture.apply([[0; 3]; 2], OutflowKind::Outflow).unwrap();
        fixture.slot += 1;
        fixture.apply([[0; 3]; 2], OutflowKind::Outflow).unwrap();
        fixture
    }

    /// Applies one instruction's vault changes; a revert leaves no trace, as
    /// on chain.
    fn apply(&mut self, change: [[i64; 3]; 2], kind: OutflowKind) -> Result<()> {
        let before = balances(self.vaults);
        let mut after_vaults = self.vaults;
        for side in 0..2 {
            for vault in 0..3 {
                after_vaults[side][vault] = (after_vaults[side][vault] as i64 + change[side][vault]) as u64;
            }
        }
        let saved = *self.market.outflow;
        let result = self
            .market
            .commit_outflows(&before, &balances(after_vaults), kind, self.slot);
        match result {
            Ok(()) => self.vaults = after_vaults,
            Err(_) => *self.market.outflow = saved,
        }
        result
    }

    fn wait(&mut self, slots: u64) {
        self.slot += slots;
    }

    fn level_atoms(&self, side: usize, meter: usize) -> u128 {
        self.market.outflow.sides[side].meters[meter].level_nad / NAD_U128
    }
}

fn out(side: usize, vault: usize, amount: i64) -> [[i64; 3]; 2] {
    let mut change = [[0; 3]; 2];
    change[side][vault] = -amount;
    change
}

fn inn(side: usize, vault: usize, amount: i64) -> [[i64; 3]; 2] {
    let mut change = [[0; 3]; 2];
    change[side][vault] = amount;
    change
}

const POOL: [[u64; 3]; 2] = [[1_000_000, 0, 0], [1_000_000, 0, 0]];

#[test]
fn emergency_ceiling_only_tightens_and_clearing_preserves_usage() {
    let mut f = Fixture::new(POOL);
    let room = |f: &Fixture, global, kind| f.market.outflow_available(f.slot, global, kind).unwrap()[BASE][0];
    assert_eq!(room(&f, 0, OutflowKind::Outflow), 100_000);
    assert_eq!(room(&f, 10_000, OutflowKind::Outflow), 100_000);
    f.market.hlp_funding_limit.risk.outflow_cap_bps = 2_000;
    f.market.hlp_funding_limit.risk.lane_share_bps = 5_000;
    assert_eq!(room(&f, 1_000, OutflowKind::Outflow), 100_000);
    assert_eq!(room(&f, 1_000, OutflowKind::Borrow), 50_000);
    assert_eq!(room(&f, 1_000, OutflowKind::Payout), 50_000);
    f.apply(out(BASE, R, 50_000), OutflowKind::Payout).unwrap();
    assert!(f.apply(out(BASE, R, 1), OutflowKind::Borrow).is_err());
    assert_eq!(room(&f, 0, OutflowKind::Outflow), 150_000);
    assert_eq!(room(&f, 300, OutflowKind::Outflow), 0);
    f.market.outflow.cap_bps = 0;
    f.apply(out(BASE, R, 150_000), OutflowKind::Outflow).unwrap();
    assert!(f.apply(out(BASE, R, 1), OutflowKind::Outflow).is_err());
}

#[test]
fn short_refill_respects_a_slower_emergency_rate_even_when_burst_is_smaller() {
    let mut f = Fixture::new(POOL);
    f.market.hlp_funding_limit.risk = OperatorRiskOverrides {
        outflow_cap_bps: 750,
        outflow_refill_hours: 6,
        ..Default::default()
    };
    f.apply(out(BASE, R, 75_000), OutflowKind::Outflow).unwrap();
    f.apply(inn(BASE, R, 75_000), OutflowKind::Outflow).unwrap();
    f.wait(6 * HOUR);
    // Preview closes the first six hours at the previous 10% daily ceiling.
    assert_eq!(f.market.outflow_available(f.slot, 0, OutflowKind::Outflow).unwrap()[BASE], [25_000; 2]);
    f.market.advance_outflow_to(f.slot).unwrap();
    f.market.outflow.cap_bps = 0;
    assert_eq!(f.level_atoms(BASE, 0), 50_000);
    f.wait(3 * HOUR);
    assert_eq!(f.market.outflow_available(f.slot, 0, OutflowKind::Outflow).unwrap()[BASE], [62_500; 2]);
    f.apply(out(BASE, R, 62_500), OutflowKind::Outflow).unwrap();
    assert!(f.apply(out(BASE, R, 1), OutflowKind::Outflow).is_err());
}

#[test]
fn floor_smoothing_and_warmup_use_operator_hours() {
    let mut f = Fixture::new(POOL);
    f.market.hlp_funding_limit.risk = OperatorRiskOverrides {
        floor_rise_hours: 72, floor_fall_hours: 1, warmup_hours: 6, ..Default::default()
    };
    let floor = |f: &Fixture| f.market.outflow.sides[0].meters[0].floor_nad / NAD_U128;
    f.market.outflow.sides[0].observed[0] = 800_000;
    f.wait(5 * HOUR);
    f.market.advance_outflow_to(f.slot).unwrap();
    assert_eq!(floor(&f), 800_000);
    f.market.outflow.sides[0].observed[0] = 400_000;
    f.wait(HOUR);
    f.market.advance_outflow_to(f.slot).unwrap();
    assert_eq!(floor(&f), 600_000);
    f.market.outflow.sides[0].observed[0] = 1_000_000;
    f.wait(72 * HOUR);
    f.market.advance_outflow_to(f.slot).unwrap();
    assert_eq!(floor(&f), 800_000);
}

#[test]
fn outflow_up_to_the_daily_cap_passes_and_one_atom_more_reverts() {
    let mut f = Fixture::new(POOL);
    // 10% of a 1,000,000 floor.
    f.apply(out(BASE, R, 100_000), OutflowKind::Outflow).unwrap();
    assert_eq!(
        f.apply(out(BASE, R, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    // The other side has its own meters.
    f.apply(out(QUOTE, R, 100_000), OutflowKind::Outflow).unwrap();
}

#[test]
fn capacity_refills_linearly_over_a_day() {
    let mut f = Fixture::new(POOL);
    f.apply(out(BASE, R, 100_000), OutflowKind::Outflow).unwrap();
    f.wait(12 * HOUR);
    // In its first day the floor follows the 900,000 balance at once, so the
    // cap is 90,000 and half a day refills 45,000 of the 100,000 used.
    let available = f.market.outflow_available(f.slot, f.market.outflow.cap_bps, OutflowKind::Outflow).unwrap()[BASE][0];
    assert_eq!(available, 35_000);
    f.apply(out(BASE, R, 35_000), OutflowKind::Outflow).unwrap();
    assert_eq!(
        f.apply(out(BASE, R, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
}

#[test]
fn a_deposit_adds_no_room_even_for_its_own_withdrawal() {
    let mut f = Fixture::new(POOL);
    // A deposit leaves the meter and the room where they were.
    f.apply(inn(BASE, C, 5_000_000), OutflowKind::Outflow).unwrap();
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CUSTODY_METER), 0);
    let room = f.market.outflow_available(f.slot, f.market.outflow.cap_bps, OutflowKind::Outflow).unwrap()[BASE];
    assert_eq!(room, [100_000, 100_000]);
    // Taking it back out is held to the custody cap like any other exit, so
    // a deposit cannot buy room for an outflow that follows it.
    f.apply(out(BASE, C, 100_000), OutflowKind::Outflow).unwrap();
    assert_eq!(
        f.apply(out(BASE, C, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
}

#[test]
fn borrows_may_fill_only_three_quarters_of_the_cap() {
    let mut f = Fixture::new(POOL);
    assert_eq!(
        f.apply(out(BASE, R, 75_001), OutflowKind::Borrow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    f.apply(out(BASE, R, 75_000), OutflowKind::Borrow).unwrap();
    // Exits still have the last quarter.
    f.apply(out(BASE, R, 25_000), OutflowKind::Outflow).unwrap();
}

#[test]
fn payouts_may_fill_only_three_quarters_of_the_cap() {
    let mut f = Fixture::new(POOL);
    // A claim or repaid leverage withdrawal pays at most 75% of the cap...
    assert_eq!(f.market.payout_room(MarketAsset::Base, f.slot).unwrap(), 75_000);
    assert_eq!(
        f.apply(out(BASE, R, 75_001), OutflowKind::Payout).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    f.apply(out(BASE, R, 75_000), OutflowKind::Payout).unwrap();
    assert_eq!(
        f.market.payout_room(MarketAsset::Base, f.slot).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    // ...so a stream of payouts leaves LP exits and collateral withdrawals the
    // last quarter, whichever of the two filled the rest.
    f.apply(out(BASE, R, 25_000), OutflowKind::Outflow).unwrap();
}

#[test]
fn a_close_payout_room_is_the_payout_room_and_zero_while_paused() {
    let mut f = Fixture::new(POOL);
    assert_eq!(f.market.close_payout_room(MarketAsset::Base, f.slot).unwrap(), 75_000);
    f.apply(out(BASE, R, 75_000), OutflowKind::Payout).unwrap();
    // Nothing fits: a close parks everything instead of reverting.
    assert_eq!(f.market.close_payout_room(MarketAsset::Base, f.slot).unwrap(), 0);
    assert_eq!(f.market.close_payout_room(MarketAsset::Quote, f.slot).unwrap(), 75_000);
    // A pause pays nothing out of a close either.
    f.market.outflow.withdrawals_paused = true;
    assert_eq!(f.market.close_payout_room(MarketAsset::Quote, f.slot).unwrap(), 0);
}

#[test]
fn a_parked_payout_moves_the_position_and_its_side_together() {
    let mut market = Market::current_layout();
    let mut position = LeveragePosition::deserialize(&mut vec![0u8; LeveragePosition::INIT_SPACE].as_slice()).unwrap();
    position.debt_asset = MarketAsset::Quote.code();
    market.park_payout(&mut position, 700).unwrap();
    market.park_payout(&mut position, 0).unwrap();
    assert_eq!(position.parked_payout, 700);
    assert_eq!(market.quote_side.reserves.parked_payout_liability, 700);
    assert_eq!(market.base_side.reserves.parked_payout_liability, 0);
    market.release_parked_payout(&mut position, 300).unwrap();
    assert_eq!((position.parked_payout, market.quote_side.reserves.parked_payout_liability), (400, 400));
    assert_eq!(
        market.release_parked_payout(&mut position, 401).unwrap_err(),
        error!(ErrorCode::BrokenInvariant)
    );
}

#[test]
fn liquidations_and_hlp_rescues_are_never_metered() {
    let mut f = Fixture::new(POOL);
    // Three caps out by liquidation, three by hLP rescue: nothing is booked,
    // nothing is refused, and only the floors see the new balances.
    f.apply(out(QUOTE, R, 300_000), OutflowKind::Liquidation).unwrap();
    f.apply(out(BASE, R, 300_000), OutflowKind::HlpRescue).unwrap();
    for side in [BASE, QUOTE] {
        assert_eq!(f.level_atoms(side, OUTFLOW_CASH_METER), 0);
        assert_eq!(f.level_atoms(side, OUTFLOW_CUSTODY_METER), 0);
        assert_eq!(f.market.outflow.sides[side].observed[R], 700_000);
    }
    // Every other outflow keeps the whole day's room on both sides.
    f.apply(out(QUOTE, R, 100_000), OutflowKind::Outflow).unwrap();
    f.apply(out(BASE, R, 100_000), OutflowKind::Outflow).unwrap();
}

#[test]
fn a_swap_moves_the_floor_without_being_metered() {
    let mut f = Fixture::new(POOL);
    // Swaps take the base reserve from 1,000,000 to 200,000: observed, not booked.
    f.market.observe_swap_reserves([200_000, 1_000_000], f.slot).unwrap();
    assert_eq!(f.market.outflow.sides[BASE].observed[R], 200_000);
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CASH_METER), 0);
    // Two quiet days later the floor is 200,000 + 800,000 / 16, so the cap is
    // 10% of 250,000, not of the pre-swap million.
    f.wait(48 * HOUR);
    f.market.advance_outflow_to(f.slot).unwrap();
    assert_eq!(f.market.outflow.cap_nad(OUTFLOW_CASH_METER, BASE, &f.market.hlp_funding_limit.risk), 25_000 * NAD as u128);
    // The swap handler records its reserves after every swap.
    let swap = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/instructions/spot/swap.rs"));
    assert!(swap.contains(".observe_swap_reserves(reserves, current_slot)?;"));
}

#[test]
fn self_liquidation_then_redeposit_buys_no_room() {
    // F1a: a flash self-liquidation releases 75,000 of collateral outside the
    // meters and repays 50,000 of quote debt; the collateral comes straight
    // back as a deposit.
    let mut f = Fixture::new([[1_000_000, 75_000, 0], [1_000_000, 0, 0]]);
    f.apply(out(BASE, C, 75_000), OutflowKind::Liquidation).unwrap();
    f.apply(inn(QUOTE, R, 50_000), OutflowKind::Liquidation).unwrap();
    f.apply(inn(BASE, C, 75_000), OutflowKind::Outflow).unwrap();
    // Custody room stays the cap, 10% of 1,075,000. Were deposits to add
    // room, the re-deposit would lift it to 182,500.
    let room = f.market.outflow_available(f.slot, f.market.outflow.cap_bps, OutflowKind::Outflow).unwrap()[BASE][1];
    assert_eq!(room, 107_500);
}

#[test]
fn collateral_exits_use_custody_room_and_cash_outflows_need_both() {
    // Collateral three times the reserve: custody floor 4,000,000, cash 1,000,000.
    let mut f = Fixture::new([[1_000_000, 3_000_000, 0], [1_000_000, 0, 0]]);
    // A 350,000 collateral exit fits the custody cap (400,000) though it is
    // 3.5 times the cash cap.
    f.apply(out(BASE, C, 350_000), OutflowKind::Outflow).unwrap();
    // A reserve outflow is held to the cash cap even with custody room left.
    assert_eq!(
        f.apply(out(BASE, R, 100_001), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    f.apply(out(BASE, R, 50_000), OutflowKind::Outflow).unwrap();
}

#[test]
fn fractional_caps_match_the_committed_payout_to_the_atom() {
    let mut f = Fixture::new(POOL);
    // The 10% cap times the 75% lane leaves 1.05 billionths extra.
    // Both meters have already spent one billionth.
    for meter in &mut f.market.outflow.sides[BASE].meters {
        meter.floor_nad = 1_000_000 * NAD_U128 + 14;
        meter.level_nad = 1;
    }
    let room = f.market.payout_room(MarketAsset::Base, f.slot).unwrap();
    assert_eq!(room, 75_000);
    assert!(f.apply(out(BASE, R, room as i64 + 1), OutflowKind::Payout).is_err());
    f.apply(out(BASE, R, room as i64), OutflowKind::Payout).unwrap();
}

#[test]
fn a_payout_room_is_the_smaller_meter_room_and_an_exact_payout_fits() {
    // Collateral three times the reserve: cash cap 100,000, custody cap
    // 400,000, so a payout may fill 75,000 and 300,000 of them.
    let mut f = Fixture::new([[1_000_000, 3_000_000, 0], [1_000_000, 0, 0]]);
    f.apply(out(BASE, C, 275_000), OutflowKind::Outflow).unwrap();
    // A reserve payout must fit both meters: custody has 25,000 left.
    assert_eq!(f.market.payout_room(MarketAsset::Base, f.slot).unwrap(), 25_000);
    assert_eq!(f.market.payout_room(MarketAsset::Quote, f.slot).unwrap(), 75_000);
    f.apply(out(BASE, R, 25_000), OutflowKind::Payout).unwrap();
    assert_eq!(
        f.market.payout_room(MarketAsset::Base, f.slot).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    // Six hours refill part of what was used, and a payout of exactly the
    // room fits.
    f.wait(6 * HOUR);
    let room = f.market.payout_room(MarketAsset::Base, f.slot).unwrap();
    assert!(room > 0);
    f.apply(out(BASE, R, room as i64), OutflowKind::Payout).unwrap();
    assert_eq!(
        f.apply(out(BASE, R, 1), OutflowKind::Payout).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
}

#[test]
fn leverage_moves_between_reserve_and_leverage_vault_are_internal() {
    let mut f = Fixture::new(POOL);
    let mut open = [[0; 3]; 2];
    open[BASE][R] = -600_000;
    open[BASE][L] = 600_000;
    f.apply(open, OutflowKind::Outflow).unwrap();
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CASH_METER), 0);
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CUSTODY_METER), 0);
}

#[test]
fn the_floor_is_set_only_across_a_slot_boundary() {
    let mut market = Market::current_layout();
    market.outflow.cap_bps = DEFAULT_OUTFLOW_CAP_BPS;
    let empty = balances([[0; 3]; 2]);
    let seeded = balances([[10_000_000, 0, 0], [0; 3]]);
    // First commit ever, then a flash seed in the next slot.
    market.commit_outflows(&empty, &empty, OutflowKind::Outflow, 5).unwrap();
    market.commit_outflows(&empty, &seeded, OutflowKind::Outflow, 6).unwrap();
    // Inside the seed slot the seed sizes nothing, so no metered exit can
    // take it back out.
    assert_eq!(market.outflow.sides[0].meters[0].floor_nad, 0);
    assert_eq!(market.outflow_available(6, market.outflow.cap_bps, OutflowKind::Outflow).unwrap()[0], [0, 0]);
    let saved = *market.outflow;
    assert_eq!(
        market
            .commit_outflows(&seeded, &empty, OutflowKind::Outflow, 6)
            .unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    *market.outflow = saved;
    // A seed that leaves within its slot by an unmetered path sets no floor.
    market.commit_outflows(&seeded, &empty, OutflowKind::Liquidation, 6).unwrap();
    market.commit_outflows(&empty, &empty, OutflowKind::Outflow, 7).unwrap();
    assert_eq!(market.outflow.sides[0].meters[0].floor_nad, 0);
}

#[test]
fn during_warmup_the_floor_falls_at_once_then_on_a_half_life() {
    let mut f = Fixture::new(POOL);
    f.apply(out(BASE, R, 100_000), OutflowKind::Outflow).unwrap();
    f.wait(1);
    f.apply([[0; 3]; 2], OutflowKind::Outflow).unwrap();
    assert_eq!(f.market.outflow.sides[BASE].meters[0].floor_nad, 900_000 * NAD as u128);
    // After the warm-up a fall takes a 12 h half-life.
    f.wait(25 * HOUR);
    // 25 h refilled 93,750 of the 100,000 used, so 80,000 fits.
    f.apply(out(BASE, R, 80_000), OutflowKind::Outflow).unwrap();
    f.wait(12 * HOUR);
    f.apply([[0; 3]; 2], OutflowKind::Outflow).unwrap();
    let floor = f.market.outflow.sides[BASE].meters[0].floor_nad / NAD as u128;
    // Half-way from 900,000 to 820,000.
    assert!((859_000..=861_000).contains(&floor), "{floor}");
}

#[test]
fn a_rise_recovers_half_in_a_day_and_seven_eighths_in_three() {
    let mut f = Fixture::new(POOL);
    f.wait(25 * HOUR);
    f.apply(inn(BASE, R, 1_000_000), OutflowKind::Outflow).unwrap();
    for (days, expected) in [(1, 1_500_000_u128), (2, 1_875_000)] {
        f.wait(days * 24 * HOUR);
        f.apply([[0; 3]; 2], OutflowKind::Outflow).unwrap();
        let floor = f.market.outflow.sides[BASE].meters[0].floor_nad / NAD as u128;
        assert!(floor.abs_diff(expected) <= 1, "{floor}");
    }
}

#[test]
fn the_pause_stops_outflows_and_hlp_rescues_but_not_liquidations_or_deposits() {
    let mut f = Fixture::new(POOL);
    f.market.outflow.withdrawals_paused = true;
    assert_eq!(
        f.apply(out(BASE, R, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::WithdrawalsPaused)
    );
    for kind in [OutflowKind::Borrow, OutflowKind::Payout] {
        assert_eq!(
            f.apply(out(BASE, R, 1), kind).unwrap_err(),
            error!(ErrorCode::WithdrawalsPaused)
        );
    }
    // An hLP rescue stops whatever it moves, its payment half included.
    for change in [out(BASE, R, 1), inn(BASE, R, 1)] {
        assert_eq!(
            f.apply(change, OutflowKind::HlpRescue).unwrap_err(),
            error!(ErrorCode::WithdrawalsPaused)
        );
    }
    f.apply(inn(BASE, R, 10), OutflowKind::Outflow).unwrap();
    f.apply(out(BASE, C, 0), OutflowKind::Liquidation).unwrap();
    f.apply(out(QUOTE, R, 10), OutflowKind::Liquidation).unwrap();
}

#[test]
fn the_operator_cap_is_the_smaller_cap_and_only_lowers_at_once() {
    let mut f = Fixture::new(POOL);
    let family = crate::state::ParameterFamily::DailyLimits.code() as usize;
    let original = f.market.parameter_revisions;
    f.market
        .lower_outflow_operator_caps([Some(60_000), None], f.slot)
        .unwrap();
    let mut expected = original;
    expected[family] += 1;
    assert_eq!(f.market.parameter_revisions, expected);
    assert_eq!(
        f.apply(out(BASE, R, 60_001), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    f.apply(out(BASE, R, 60_000), OutflowKind::Outflow).unwrap();
    // Raising, or clearing, is not an instant change.
    assert_eq!(
        f.market
            .lower_outflow_operator_caps([Some(70_000), None], f.slot)
            .unwrap_err(),
        error!(ErrorCode::InvalidParameterUpdate)
    );
    assert_eq!(
        f.market
            .lower_outflow_operator_caps([Some(0), None], f.slot)
            .unwrap_err(),
        error!(ErrorCode::InvalidParameterUpdate)
    );
    assert_eq!(f.market.parameter_revisions, expected);
    f.market.invalidate_pending_outflow_caps().unwrap();
    assert_eq!(f.market.parameter_revisions[family], original[family] + 2);
}

#[test]
fn an_operator_cut_never_takes_the_cap_below_five_percent_of_the_floor() {
    let mut f = Fixture::new(POOL);
    // Cutting to one atom leaves 5% of the 1,000,000 floor per day.
    f.market.lower_outflow_operator_caps([Some(1), Some(1)], f.slot).unwrap();
    f.apply(out(BASE, R, 50_000), OutflowKind::Outflow).unwrap();
    assert_eq!(
        f.apply(out(BASE, R, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    // A protocol share under 5% still applies.
    f.market.outflow.cap_bps = 300;
    f.apply(out(QUOTE, R, 30_000), OutflowKind::Outflow).unwrap();
    assert_eq!(
        f.apply(out(QUOTE, R, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
}

#[test]
fn a_transfer_fee_withheld_in_a_vault_is_not_custody() {
    use spl_token_2022::{
        extension::{transfer_fee::TransferFeeAmount, BaseStateWithExtensionsMut, ExtensionType, StateWithExtensionsMut},
        state::{Account as TokenAccount, AccountState},
    };
    let size = ExtensionType::try_calculate_account_len::<TokenAccount>(&[ExtensionType::TransferFeeAmount]).unwrap();
    let mut data = vec![0u8; size];
    {
        let mut account = StateWithExtensionsMut::<TokenAccount>::unpack_uninitialized(&mut data).unwrap();
        account.base.amount = 1_000;
        account.base.state = AccountState::Initialized;
        account.pack_base();
        account.init_account_type().unwrap();
        account.init_extension::<TransferFeeAmount>(true).unwrap().withheld_amount = 7.into();
    }
    let key = Pubkey::new_unique();
    let owner = anchor_spl::token_2022::Token2022::id();
    let mut lamports = 1;
    // Writable, as a vault an instruction can move must be.
    let info = AccountInfo::new(&key, false, true, &mut lamports, &mut data, &owner, false, 0);
    let mut market = Market::current_layout();
    market.base_side.reserve_vault = key;
    let snapshot = CustodySnapshot::take(&market, std::slice::from_ref(&info), &[]).unwrap();
    // The mint's withdraw authority can sweep the 7 withheld atoms at any
    // time, so only the spendable 1,000 count.
    assert_eq!(snapshot.before.amounts[0][0], Some(1_000));
    // The withheld fee is read for an instruction's change only.
    assert_eq!(snapshot.before.withheld[0][0], 7);
}

#[test]
fn a_transfer_fee_paid_between_canonical_vaults_is_not_an_outflow() {
    let mut f = Fixture::new(POOL);
    // Payouts use the whole base lane.
    f.apply(out(BASE, R, 50_000), OutflowKind::Payout).unwrap();
    // A leverage move of 10,000 from the reserve to the leverage vault pays a
    // 1% transfer fee, withheld in the destination: custody keeps every atom.
    let moved = |f: &Fixture| {
        let before = balances(f.vaults);
        let mut after = before;
        after.amounts[BASE][R] = Some(f.vaults[BASE][R] - 10_000);
        after.amounts[BASE][L] = Some(f.vaults[BASE][L] + 9_900);
        after.withheld[BASE][L] = 100;
        (before, after)
    };
    let (before, after) = moved(&f);
    f.market.commit_outflows(&before, &after, OutflowKind::Payout, f.slot).unwrap();
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CASH_METER), 50_000);
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CUSTODY_METER), 50_000);
    // It removes nothing, so the pause lets it through as well.
    f.market.outflow.withdrawals_paused = true;
    f.market.commit_outflows(&before, &after, OutflowKind::Payout, f.slot).unwrap();
}

#[test]
fn the_guardian_switches_guards_on_only() {
    assert!(guarded_flag(false, Some(true), false));
    assert!(guarded_flag(true, Some(false), false));
    assert!(!guarded_flag(true, Some(false), true));
    assert!(guarded_flag(true, None, true));
    assert!(!guarded_flag(false, None, false));
    let deployer = Pubkey::new_unique();
    let mut authority = FutarchyAuthority::initialize(
        Pubkey::new_unique(),
        None,
        None,
        0,
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        255,
        deployer,
    )
    .unwrap();
    // The deployer is the only guardian at init.
    assert_eq!(authority.guardians.keys[0], deployer);
    assert!(authority.guardians.keys[1..].iter().all(|key| *key == Pubkey::default()));
    assert_eq!(guard_role(deployer, &authority), Some(false));
    // Every listed guardian may switch guards on; a replaced one may not.
    let listed = [Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique()];
    authority.guardians = FutarchyAuthority::guardian_slots(&listed).unwrap();
    authority.validate().unwrap();
    assert_eq!(guard_role(authority.authority, &authority), Some(true));
    for guardian in listed {
        assert_eq!(guard_role(guardian, &authority), Some(false));
    }
    assert_eq!(guard_role(deployer, &authority), None);
    assert_eq!(guard_role(Pubkey::new_unique(), &authority), None);
    // An unused slot never makes the default key a guardian.
    assert_eq!(guard_role(Pubkey::default(), &authority), None);
    assert_eq!(authority.outflow_cap_bps, 0);
    authority.outflow_cap_bps = DEFAULT_OUTFLOW_CAP_BPS;
    authority.validate().unwrap();
    authority.outflow_cap_bps = 10_001;
    assert_eq!(authority.validate().unwrap_err(), error!(ErrorCode::InvalidOutflowCap));
}

#[test]
fn guardian_lists_are_one_to_five_distinct_keys() {
    let keys: Vec<Pubkey> = (0..6).map(|_| Pubkey::new_unique()).collect();
    let invalid = |list: &[Pubkey]| {
        assert_eq!(
            FutarchyAuthority::guardian_slots(list).unwrap_err(),
            error!(ErrorCode::InvalidGuardianList)
        )
    };
    invalid(&[]);
    invalid(&keys);
    invalid(&[keys[0], keys[1], keys[0]]);
    invalid(&[keys[0], Pubkey::default()]);
    invalid(&[Pubkey::default()]);
    let five = FutarchyAuthority::guardian_slots(&keys[..5]).unwrap();
    assert_eq!(five.keys.as_slice(), &keys[..5]);
    let one = FutarchyAuthority::guardian_slots(&keys[..1]).unwrap();
    assert_eq!(one.keys[0], keys[0]);
    assert!(one.keys[1..].iter().all(|key| *key == Pubkey::default()));
    // The one-pass codec writes the derived layout: the keys back to back.
    let bytes = five.try_to_vec().unwrap();
    assert_eq!(bytes, keys[..5].iter().flat_map(|key| key.to_bytes()).collect::<Vec<u8>>());
    assert_eq!(crate::state::Guardians::try_from_slice(&bytes).unwrap(), five);

    // validate() rejects a stored list with a gap, a duplicate or no member.
    let mut authority = FutarchyAuthority::initialize(
        Pubkey::new_unique(),
        None,
        None,
        0,
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        255,
        keys[0],
    )
    .unwrap();
    authority.guardians.keys = [keys[0], Pubkey::default(), keys[1], Pubkey::default(), Pubkey::default()];
    assert_eq!(authority.validate().unwrap_err(), error!(ErrorCode::InvalidGuardianList));
    authority.guardians.keys = [keys[0], keys[0], Pubkey::default(), Pubkey::default(), Pubkey::default()];
    assert_eq!(authority.validate().unwrap_err(), error!(ErrorCode::InvalidGuardianList));
    authority.guardians.keys = [Pubkey::default(); 5];
    assert_eq!(authority.validate().unwrap_err(), error!(ErrorCode::InvalidGuardianList));
}

#[test]
fn v1_store_bundle_stops_at_the_borrow() {
    // Omnipair v1 stORE/USDC, 2026-12-14 (base = stORE, quote = USDC, 6 dp),
    // cash before the attack.
    let atoms = |x: f64| (x * 1e6).round() as i64;
    let mut f = Fixture::new([[atoms(53.58) as u64, 0, 0], [atoms(3_098.52) as u64, 0, 0]]);
    let mut add = [[0; 3]; 2];
    add[BASE][R] = atoms(53.58);
    add[QUOTE][R] = atoms(4_486.70);
    f.apply(add, OutflowKind::Outflow).unwrap();
    f.apply(inn(QUOTE, C, atoms(3_589.36)), OutflowKind::Outflow).unwrap();
    // The flash-funded liquidity add buys no room, so the 24.48 stORE borrow
    // meets half of 10% of the 53.58 stORE that stood before it.
    assert_eq!(
        f.apply(out(BASE, R, atoms(24.48)), OutflowKind::Borrow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    // Taking the added liquidity back out is held to the same cap.
    let mut remove = [[0; 3]; 2];
    remove[BASE][R] = -atoms(53.04);
    remove[QUOTE][R] = -atoms(4_441.39);
    assert_eq!(
        f.apply(remove, OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
}


#[test]
fn every_custody_entry_point_is_metered_with_its_kind() {
    // Every entry point that moves an asset into or out of market custody
    // (docs/OUTFLOW_BREAKER.md), with the kind it is metered as.
    const METERED: &[(&str, &str)] = &[
        ("claim_referral_interest", "Payout"),
        ("settle_protocol_auction", "Payout"),
        ("claim_operator_revenue", "Payout"),
        ("add_liquidity", "Outflow"),
        ("open_liquidity_gates", "Outflow"),
        ("remove_liquidity", "Outflow"),
        ("harvest", "Payout"),
        ("begin_hlp_flash", "HlpRescue"),
        ("settle_hlp_flash", "HlpRescue"),
        ("close_insolvent_hlp", "HlpRescue"),
        ("begin_flash_liquidation", "Liquidation"),
        ("emergency_liquidation", "Liquidation"),
        ("settle_flash_liquidation", "Liquidation"),
        ("deposit_collateral", "Outflow"),
        ("withdraw_collateral", "Outflow"),
        ("borrow", "Borrow"),
        ("repay", "Outflow"),
        ("donate_collateral", "Outflow"),
        ("withdraw_all_collateral", "Outflow"),
        ("withdraw_repaid_leverage", "Payout"),
        ("withdraw_parked_payout", "Payout"),
        ("open_leverage", "Outflow"),
        ("close_leverage", "Payout"),
        ("delegated_close_leverage", "Payout"),
        ("increase_leverage", "Outflow"),
        ("decrease_leverage", "Payout"),
        ("add_leverage_margin", "Outflow"),
        ("repay_leverage", "Outflow"),
        ("deposit_single_sided", "Outflow"),
        ("withdraw_single_sided", "Outflow"),
    ];
    // Wrapped for the ledger check but not metered: these move no custody,
    // and swaps are outside the breaker by the owner's decision.
    const UNMETERED: &[&str] = &["execute_operator_change", "initialize_yield_accounts", "swap"];
    let lib = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"));
    let body = |name: &str| {
        let start = lib
            .find(&format!("    pub fn {name}<"))
            .or_else(|| lib.find(&format!("    pub fn {name}(")))
            .unwrap_or_else(|| panic!("entry point {name} not found"));
        let end = lib[start + 1..]
            .find("\n    pub fn ")
            .map_or(lib.len(), |offset| start + 1 + offset);
        &lib[start..end]
    };
    for (name, kind) in METERED {
        let body = body(name);
        assert!(
            body.contains("ledger_checked!(") || body.contains("outflow_metered!("),
            "{name} is not metered"
        );
        assert!(body.contains(&format!("OutflowKind::{kind},")), "{name} is not metered as {kind}");
        assert!(!body.contains("OutflowKind::None"), "{name} skips the breaker");
    }
    for (index, _) in lib.match_indices("OutflowKind::None,") {
        let name_start = lib[..index].rfind("    pub fn ").unwrap() + "    pub fn ".len();
        let name: String = lib[name_start..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        assert!(UNMETERED.contains(&name.as_str()), "{name} skips the breaker");
    }
    // A handler that returns early must still be metered on that path.
    assert_eq!(body("withdraw_single_sided").matches("OutflowKind::Outflow,").count(), 2);
}

#[test]
fn breaker_decay_tracks_the_exponential_at_every_half_life() {
    let half_lives = [OUTFLOW_FLOOR_FALL_HALF_LIFE_MS, OUTFLOW_FLOOR_RISE_HALF_LIFE_MS];
    for half_life in half_lives {
        for slots in [1u64, 2, 37, 150, 1_000, 9_000, 54_000, 216_000, 864_000, 5_000_000] {
            let dt = slots_to_ms(1, 1 + slots).unwrap();
            let exact = (-(dt as f64) / half_life as f64).exp2() * NAD as f64;
            let got = decay_nad(1, 1 + slots, half_life) as f64;
            assert!(
                (got - exact).abs() <= 200.0,
                "half-life {half_life} ms, {slots} slots: {got} vs {exact}"
            );
        }
        // A whole number of half-lives halves exactly.
        let slots_per_half_life = half_life / slots_to_ms(1, 2).unwrap();
        assert_eq!(decay_nad(1, 1 + 2 * slots_per_half_life, half_life), NAD / 4);
    }
    assert_eq!(decay_nad(5, 5, OUTFLOW_FLOOR_FALL_HALF_LIFE_MS), NAD);
}

#[test]
fn the_batched_breaker_codec_is_the_derived_borsh_layout() {
    // Derived Borsh, which the IDL describes, over the same fields.
    #[derive(AnchorSerialize)]
    struct Twin {
        withdrawals_paused: bool,
        cap_bps: u16,
        last_slot: u64,
        sides: [crate::state::OutflowSide; 2],
    }
    let mut state = OutflowState {
        withdrawals_paused: true,
        cap_bps: 0x0102,
        last_slot: 0x0304_0506_0708_090a,
        ..OutflowState::default()
    };
    for (index, side) in state.sides.iter_mut().enumerate() {
        let seed = index as u64 * 1_000 + 1;
        for (m, meter) in side.meters.iter_mut().enumerate() {
            meter.level_nad = u128::MAX - (u128::from(seed + m as u64) << 64);
            meter.floor_nad = u128::from(seed + 10 + m as u64) << 80;
            meter.floor_init_slot = seed + 20 + m as u64;
        }
        side.observed = [seed + 30, seed + 31, seed + 32];
        side.leverage_vault = Pubkey::new_unique();
        side.operator_cap = seed + 40;
    }
    let twin = Twin {
        withdrawals_paused: state.withdrawals_paused,
        cap_bps: state.cap_bps,
        last_slot: state.last_slot,
        sides: state.sides,
    };
    let derived = twin.try_to_vec().unwrap();
    assert_eq!(state.try_to_vec().unwrap(), derived);
    assert_eq!(derived.len(), OutflowState::INIT_SPACE);
    assert_eq!(OutflowState::try_from_slice(&derived).unwrap(), state);
    // A flag byte other than 0 or 1 is rejected, as derived Borsh rejects it.
    let mut invalid = derived;
    invalid[0] = 2;
    assert!(OutflowState::try_from_slice(&invalid).is_err());
}

mod formal {
    include!("../formal/outflow.rs");
}
