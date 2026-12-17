use super::*;
use crate::{
    constants::{PRICE_SCALE, TARGET_MS_PER_SLOT},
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
    /// Balances stand for a slot boundary so both floors are set; price 1:1.
    fn new(vaults: [[u64; 3]; 2]) -> Self {
        let mut market = Market::current_layout();
        market.base_side.asset_decimals = 6;
        market.quote_side.asset_decimals = 6;
        market.outflow.cap_bps = DEFAULT_OUTFLOW_CAP_BPS;
        market.amm.last_trade_price_e18 = PRICE_SCALE;
        market.amm.price_ema_e18 = PRICE_SCALE;
        market.risk.base_price_ema_e18 = PRICE_SCALE;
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

    fn level_atoms(&self, side: usize, meter: usize) -> i128 {
        self.market.outflow.sides[side].meters[meter].level_nad / NAD as i128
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

fn swap(in_side: usize, amount_in: i64, amount_out: i64) -> [[i64; 3]; 2] {
    let mut change = [[0; 3]; 2];
    change[in_side][R] = amount_in;
    change[1 - in_side][R] = -amount_out;
    change
}

const POOL: [[u64; 3]; 2] = [[1_000_000, 0, 0], [1_000_000, 0, 0]];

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
fn a_deposit_withdrawn_at_once_nets_out_and_cannot_fill_the_bucket() {
    let mut f = Fixture::new(POOL);
    // A flash-sized deposit and withdrawal in one slot leave the meter where it was.
    f.apply(inn(BASE, C, 5_000_000), OutflowKind::Outflow).unwrap();
    f.apply(out(BASE, C, 5_000_000), OutflowKind::Outflow).unwrap();
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CUSTODY_METER), 0);
    f.apply(out(BASE, R, 100_000), OutflowKind::Outflow).unwrap();
}

#[test]
fn credit_decays_with_a_six_hour_half_life() {
    let mut f = Fixture::new(POOL);
    f.apply(inn(BASE, R, 400_000), OutflowKind::Outflow).unwrap();
    f.wait(6 * HOUR);
    f.apply([[0; 3]; 2], OutflowKind::Outflow).unwrap();
    let credit = -f.level_atoms(BASE, OUTFLOW_CASH_METER);
    assert!((199_000..=201_000).contains(&credit), "{credit}");
}

#[test]
fn borrows_may_fill_only_half_the_cap() {
    let mut f = Fixture::new(POOL);
    assert_eq!(
        f.apply(out(BASE, R, 50_001), OutflowKind::Borrow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
    f.apply(out(BASE, R, 50_000), OutflowKind::Borrow).unwrap();
    // Exits still have the other half.
    f.apply(out(BASE, R, 50_000), OutflowKind::Outflow).unwrap();
}

#[test]
fn a_liquidation_counts_only_its_output_excess_over_the_inputs_risk_ema_value() {
    let mut f = Fixture::new(POOL);
    // 300,000 quote out for 301,000 base in at a 1:1 risk EMA: no excess, and
    // the 1,000 base overpaid is credit.
    f.apply(swap(BASE, 301_000, 300_000), OutflowKind::Liquidation).unwrap();
    assert_eq!(f.level_atoms(QUOTE, OUTFLOW_CASH_METER), 0);
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CASH_METER), -1_000);
    // One atom in, two caps out: the excess is booked, never refused.
    f.apply(swap(BASE, 1, 200_001), OutflowKind::Liquidation).unwrap();
    assert_eq!(f.level_atoms(QUOTE, OUTFLOW_CASH_METER), 200_000);
}

#[test]
fn a_liquidation_overpay_credits_the_side_a_later_excess_draws() {
    let mut f = Fixture::new(POOL);
    // 150,000 quote in for 100,000 base worth 100,000 at the risk EMA.
    f.apply(swap(QUOTE, 150_000, 100_000), OutflowKind::Liquidation).unwrap();
    assert_eq!(f.level_atoms(QUOTE, OUTFLOW_CASH_METER), -50_000);
    // 150,000 quote out for 100,000 base: an excess of 50,000 the credit covers.
    f.apply(swap(BASE, 100_000, 150_000), OutflowKind::Liquidation).unwrap();
    assert_eq!(f.level_atoms(QUOTE, OUTFLOW_CASH_METER), 0);
}

#[test]
fn an_unpriced_liquidation_input_offsets_nothing() {
    let mut f = Fixture::new(POOL);
    f.market.risk.base_price_ema_e18 = 0;
    f.apply(swap(BASE, 1_000_000, 100_001), OutflowKind::Liquidation).unwrap();
    assert_eq!(f.level_atoms(QUOTE, OUTFLOW_CASH_METER), 100_001);
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CASH_METER), 0);
}

#[test]
fn a_swap_moves_the_floor_without_being_metered() {
    let mut f = Fixture::new(POOL);
    let key = Pubkey::new_unique();
    f.market.base_side.reserve_vault = key;
    let owner = Token::id();
    let mut lamports = 1;
    let mut data = vec![0u8; 165];
    data[64..72].copy_from_slice(&200_000u64.to_le_bytes());
    let info = AccountInfo::new(&key, false, true, &mut lamports, &mut data, &owner, false, 0);
    // Swaps take the base reserve from 1,000,000 to 200,000: observed, not booked.
    f.market.observe_swap_reserves(std::slice::from_ref(&info), f.slot).unwrap();
    assert_eq!(f.market.outflow.sides[BASE].observed[R], 200_000);
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CASH_METER), 0);
    // Two quiet days later the floor is 200,000 + 800,000 / 16, so the cap is
    // 10% of 250,000, not of the pre-swap million.
    f.wait(48 * HOUR);
    f.market.advance_outflow_to(f.slot).unwrap();
    assert_eq!(f.market.outflow.cap_nad(OUTFLOW_CASH_METER, BASE), 25_000 * NAD as u128);
    // The swap handler records its reserves after every swap.
    let swap = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/instructions/spot/swap.rs"));
    assert!(swap.contains(".observe_swap_reserves(&reserves, current_slot)?;"));
}

#[test]
fn liquidations_are_booked_above_the_cap_but_never_reverted() {
    let mut f = Fixture::new(POOL);
    // Emergency liquidation paying 300,000 of debt-side surplus out.
    f.apply(out(QUOTE, R, 300_000), OutflowKind::Liquidation).unwrap();
    assert_eq!(f.level_atoms(QUOTE, OUTFLOW_CASH_METER), 300_000);
    // Later outflows on that side wait.
    assert_eq!(
        f.apply(out(QUOTE, R, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::OutflowLimitExceeded)
    );
}

#[test]
fn a_flash_liquidation_unit_books_its_net_not_the_released_collateral() {
    let mut f = Fixture::new([[1_000_000, 500_000, 0], [1_000_000, 0, 0]]);
    // Begin releases 105,000 of base collateral; settle repays 100,000 quote.
    f.apply(out(BASE, C, 105_000), OutflowKind::LiquidationBegin).unwrap();
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CUSTODY_METER), 0);
    f.apply(inn(QUOTE, R, 100_000), OutflowKind::LiquidationSettle).unwrap();
    // Only the 5,000 bonus is booked, on the collateral side.
    assert_eq!(f.level_atoms(BASE, OUTFLOW_CUSTODY_METER), 5_000);
    assert_eq!(f.market.outflow.pending_unit, [[0; 2]; 2]);
}

#[test]
fn self_liquidation_then_redeposit_launders_no_credit() {
    // F1a: release 75,000 of collateral by liquidation, put it back as fresh collateral.
    let mut f = Fixture::new([[1_000_000, 75_000, 0], [1_000_000, 0, 0]]);
    f.apply(out(BASE, C, 75_000), OutflowKind::LiquidationBegin).unwrap();
    f.apply(inn(QUOTE, R, 50_000), OutflowKind::LiquidationSettle).unwrap();
    f.apply(inn(BASE, C, 75_000), OutflowKind::Outflow).unwrap();
    // Custody room is the cap (10% of 1,075,000) plus the repaid debt's EMA
    // value (50,000 at 1:1), the swap-at-EMA residual. Excluding liquidations
    // would leave the whole 75,000 re-deposit as credit: 182,500.
    let room = f.market.outflow_available(f.slot, f.market.outflow.cap_bps, OutflowKind::Outflow).unwrap()[BASE][1];
    assert_eq!(room, 157_500);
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
    // First commit ever, then a flash seed and its removal in the same slot.
    market.commit_outflows(&empty, &empty, OutflowKind::Outflow, 5).unwrap();
    market.commit_outflows(&empty, &seeded, OutflowKind::Outflow, 6).unwrap();
    market.commit_outflows(&seeded, &empty, OutflowKind::Outflow, 6).unwrap();
    // Inside the seed slot the removed seed sizes nothing.
    assert_eq!(market.outflow.sides[0].meters[0].floor_nad, 0);
    assert_eq!(market.outflow_available(6, market.outflow.cap_bps, OutflowKind::Outflow).unwrap()[0], [0, 0]);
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
fn a_rise_recovers_about_87_percent_in_seven_days() {
    let mut f = Fixture::new(POOL);
    f.wait(25 * HOUR);
    f.apply(inn(BASE, R, 1_000_000), OutflowKind::Outflow).unwrap();
    f.wait(7 * 24 * HOUR);
    f.apply([[0; 3]; 2], OutflowKind::Outflow).unwrap();
    let floor = f.market.outflow.sides[BASE].meters[0].floor_nad / NAD as u128;
    assert!((1_860_000..=1_880_000).contains(&floor), "{floor}");
}

#[test]
fn the_pause_stops_outflows_and_hlp_rescues_but_not_liquidations_or_deposits() {
    let mut f = Fixture::new(POOL);
    f.market.outflow.withdrawals_paused = true;
    assert_eq!(
        f.apply(out(BASE, R, 1), OutflowKind::Outflow).unwrap_err(),
        error!(ErrorCode::WithdrawalsPaused)
    );
    assert_eq!(
        f.apply(out(BASE, R, 1), OutflowKind::Borrow).unwrap_err(),
        error!(ErrorCode::WithdrawalsPaused)
    );
    assert_eq!(
        f.apply(inn(BASE, R, 1), OutflowKind::HlpRescueBegin).unwrap_err(),
        error!(ErrorCode::WithdrawalsPaused)
    );
    f.apply(inn(BASE, R, 10), OutflowKind::Outflow).unwrap();
    f.apply(out(BASE, C, 0), OutflowKind::LiquidationBegin).unwrap();
    f.apply(out(QUOTE, R, 10), OutflowKind::LiquidationSettle).unwrap();
}

#[test]
fn the_operator_cap_is_the_smaller_cap_and_only_lowers_at_once() {
    let mut f = Fixture::new(POOL);
    f.market
        .lower_outflow_operator_caps([Some(60_000), None], f.slot)
        .unwrap();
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
}

#[test]
fn the_guardian_switches_guards_on_only() {
    assert!(guarded_flag(false, Some(true), false));
    assert!(guarded_flag(true, Some(false), false));
    assert!(!guarded_flag(true, Some(false), true));
    assert!(guarded_flag(true, None, true));
    assert!(!guarded_flag(false, None, false));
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
    )
    .unwrap();
    let guardian = Pubkey::new_unique();
    authority.guardian = guardian;
    assert_eq!(guard_role(authority.authority, &authority), Some(true));
    assert_eq!(guard_role(guardian, &authority), Some(false));
    assert_eq!(guard_role(Pubkey::new_unique(), &authority), None);
    assert_eq!(authority.outflow_cap_bps, DEFAULT_OUTFLOW_CAP_BPS);
    authority.outflow_cap_bps = 0;
    assert_eq!(authority.validate().unwrap_err(), error!(ErrorCode::InvalidOutflowCap));
}

#[test]
fn v1_store_bundle_stops_at_remove_liquidity() {
    // Omnipair v1 stORE/USDC, 2026-12-14 (base = stORE, quote = USDC, 6 dp),
    // cash before the attack and an EMA of 83.74 USDC per stORE.
    let atoms = |x: f64| (x * 1e6).round() as i64;
    let mut f = Fixture::new([[atoms(53.58) as u64, 0, 0], [atoms(3_098.52) as u64, 0, 0]]);
    let price = 83.74f64;
    f.market.risk.base_price_ema_e18 = (price * 1e18) as u128;
    let mut add = [[0; 3]; 2];
    add[BASE][R] = atoms(53.58);
    add[QUOTE][R] = atoms(4_486.70);
    f.apply(add, OutflowKind::Outflow).unwrap();
    f.apply(inn(QUOTE, C, atoms(3_589.36)), OutflowKind::Outflow).unwrap();
    f.apply(out(BASE, R, atoms(24.48)), OutflowKind::Borrow).unwrap();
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
        ("claim_referral_interest", "Outflow"),
        ("settle_protocol_auction", "Outflow"),
        ("claim_operator_revenue", "Outflow"),
        ("add_liquidity", "Outflow"),
        ("open_liquidity_gates", "Outflow"),
        ("remove_liquidity", "Outflow"),
        ("harvest", "Outflow"),
        ("begin_hlp_flash", "HlpRescueBegin"),
        ("settle_hlp_flash", "HlpRescueSettle"),
        ("close_insolvent_hlp", "HlpRescue"),
        ("begin_flash_liquidation", "LiquidationBegin"),
        ("emergency_liquidation", "Liquidation"),
        ("settle_flash_liquidation", "LiquidationSettle"),
        ("deposit_collateral", "Outflow"),
        ("withdraw_collateral", "Outflow"),
        ("borrow", "Borrow"),
        ("repay", "Outflow"),
        ("donate_collateral", "Outflow"),
        ("withdraw_all_collateral", "Outflow"),
        ("withdraw_repaid_leverage", "Outflow"),
        ("open_leverage", "Outflow"),
        ("close_leverage", "Outflow"),
        ("delegated_close_leverage", "Outflow"),
        ("increase_leverage", "Outflow"),
        ("decrease_leverage", "Outflow"),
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
    let half_lives = [
        OUTFLOW_CREDIT_HALF_LIFE_MS,
        OUTFLOW_FLOOR_FALL_HALF_LIFE_MS,
        OUTFLOW_FLOOR_RISE_HALF_LIFE_MS,
    ];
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
    assert_eq!(decay_nad(5, 5, OUTFLOW_CREDIT_HALF_LIFE_MS), NAD);
}

#[test]
fn the_batched_breaker_codec_is_the_derived_borsh_layout() {
    // Derived Borsh, which the IDL describes, over the same fields.
    #[derive(AnchorSerialize)]
    struct Twin {
        withdrawals_paused: bool,
        cap_bps: u16,
        last_slot: u64,
        pending_unit: [[i128; 2]; 2],
        sides: [crate::state::OutflowSide; 2],
    }
    let mut state = OutflowState {
        withdrawals_paused: true,
        cap_bps: 0x0102,
        last_slot: 0x0304_0506_0708_090a,
        pending_unit: [[-1, 2 << 70], [i128::MIN, i128::MAX]],
        ..OutflowState::default()
    };
    for (index, side) in state.sides.iter_mut().enumerate() {
        let seed = index as u64 * 1_000 + 1;
        for (m, meter) in side.meters.iter_mut().enumerate() {
            meter.level_nad = -((seed + m as u64) as i128) << 64;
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
        pending_unit: state.pending_unit,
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
