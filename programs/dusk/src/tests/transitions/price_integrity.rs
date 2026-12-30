// Price integrity across whole transitions (docs/PRICE_INTEGRITY.md).
//
// Every state-changing transition either keeps the executable price and the
// quote for finite trades, within the rounding its own arithmetic allows, or
// moves them exactly as the economic event that authorizes it models. These
// tests apply each instruction family through the transition functions its
// instruction calls, on random valid markets, and check that frame:
//
// - accounting only (borrow, repay, collateral, interest accrual and claims,
//   protocol booking, junior seed funding, direct srLP burns, leverage
//   repayment, the outflow meter, operator changes): the priced point, the
//   curve (center, shape, oracle report) and every probe quote are kept;
// - LP share moves (srLP and hLP entry and exit): the price is kept, and the
//   priced point scales with the ordinary shares that own it;
// - losses (EMA write-off, external flash close, hLP terminal close, flash
//   rescue): the price is kept, the priced point only shrinks down its own
//   price ray and no probe quote grows;
// - authorized movers (swap, curve-sold liquidation, depth refill, recenter,
//   ramp, oracle report): the end state is the event's modeled endpoint.
//
// A refused transition (an error before any state is written) is skipped:
// refusals are not price effects. `PI_CASES` and `PI_SEED` widen a run.
use super::*;
use crate::state::{BorrowPosition, ConcentratedCurveParameters, MarketParameterUpdate};
use crate::transitions::leverage::PreparedLeverageSwap;
use crate::transitions::amm::SpotPrices;
use rand::{rngs::StdRng, Rng, SeedableRng};

fn cases() -> usize {
    std::env::var("PI_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(24)
}

fn seed() -> u64 {
    std::env::var("PI_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x5eed_2026)
}

fn atom_nad(m: &Market, asset: MarketAsset) -> u128 {
    m.normalize_amount(1, m.side(asset).asset_decimals).unwrap()
}

// ---------------------------------------------------------------------------
// Observables
// ---------------------------------------------------------------------------

/// Everything the executable curve is a function of, besides fees and the
/// hLP book: the priced point, the center, the shape and the oracle report.
#[derive(Clone, Debug)]
struct View {
    wiped: bool,
    initialized: bool,
    point: ConcentratedCurvePoint,
    inventory: ConcentratedCurvePoint,
    spot: Option<SpotPrices>,
    center: u128,
    params: ConcentratedCurveParameters,
    oracle_price: u128,
    cache: crate::state::ConcentratedCurveCache,
    supply: u64,
    owners: u64,
}

fn view(m: &Market) -> View {
    let wiped = m.curve_wiped();
    let live = !wiped && m.amm.initialized;
    View {
        wiped,
        initialized: m.amm.initialized,
        point: if live { m.ordinary_curve_point_nad().unwrap_or_default() } else { ConcentratedCurvePoint::default() },
        inventory: if live { m.ordinary_inventory_point_nad().unwrap_or_default() } else { ConcentratedCurvePoint::default() },
        spot: if live { m.current_concentrated_spot_prices_e18().ok().flatten() } else { None },
        center: m.amm.center_price_e18,
        params: m.config.amm.concentrated_curve_parameters().unwrap_or_default(),
        oracle_price: m.oracle.runtime.observation().map(|o| o.price_e18).unwrap_or(0),
        cache: m.amm.concentrated_curve_cache,
        supply: m.base_side.shares.srlp_supply,
        owners: m.base_side.shares.srlp_supply - m.base_hlp_vault.srlp_shares - m.quote_hlp_vault.srlp_shares,
    }
}

/// A finite trade the quote function is probed with.
#[derive(Clone, Copy, Debug)]
struct Probe {
    asset_in: MarketAsset,
    amount: u64,
}

/// Trades of 1e-5, 1e-3, 1e-2 and 1e-1 of the priced input coordinate, both
/// directions.
fn probes(m: &Market) -> Vec<Probe> {
    let point = view(m).point;
    let mut out = Vec::new();
    for (asset_in, coordinate) in [(MarketAsset::Base, point.base_reserve), (MarketAsset::Quote, point.quote_reserve)] {
        let atoms = coordinate / atom_nad(m, asset_in);
        for divisor in [100_000_u128, 1_000, 100, 10] {
            let amount = u64::try_from(atoms / divisor).unwrap_or(u64::MAX).max(1);
            out.push(Probe { asset_in, amount });
        }
    }
    out
}

/// One executable quote: the output, and the hLP settlement rounding the
/// trade paid first out of its input (`SwapRequest::prepare`: "the trade
/// rebuilds the vaults, so it pays for the rounding first and trades what is
/// left"). That rounding is a per-trade charge of the vault rebuild, not a
/// price: two states that price identically can charge an atom or two more
/// or less of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Q {
    slot: u64,
    out: u64,
    net: u64,
    fee: u64,
    base_fee: u64,
    volatility: u64,
    divergence: u64,
    bonus: u64,
    rounding: u64,
}

/// Keep the original curve-depth certificate on the full ordinary sale.
/// Check the live route alongside it. Gross customer proceeds can change in
/// either direction when vault participation or the maturity fee changes.
/// Each instruction binds its oracle report afresh (`bind_oracle`), so a guided
/// quote starts from a fresh runtime here too: clones share the bound
/// context's curve memo, and the certified solver's output can depend, by a
/// few atoms within its certification slack, on what that memo already holds.
fn quote(m: &Market, slot: u64, probe: Probe) -> Option<Q> {
    quote_result(m, slot, probe).ok()
}

fn quote_result(m: &Market, slot: u64, probe: Probe) -> Result<Q> {
    let mut scratch = m.clone();
    if scratch.oracle.policy.lambda_bps > 0 {
        let observation = scratch.oracle.runtime.observation()?;
        scratch.oracle.runtime = RuntimePricing::bind(scratch.oracle.policy, observation);
    }
    let request = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in: probe.asset_in,
        reserve_credit: probe.amount,
        protocol_fee_bps: 0,
    };
    // A routed spot fill cannot change its opening mark or create a fee
    // outside the three destinations. Check the actual cash debits after
    // settlement too. A guided quote gets an independent observation cache.
    let mut live = scratch.clone();
    fresh_runtime(&mut live);
    let routed = request.prepare(&mut live);
    let ordinary = request.prepare_ordinary_reference(&mut scratch);
    if let Ok(mut trade) = routed {
        let q = trade.quote;
        let fee = q.fee;
        assert_eq!(
            fee.total_fee_debit,
            fee.claimable_fee_debit + fee.retained_surcharge + fee.spot_fills.premium.iter().sum::<u64>()
        );
        assert_eq!(
            probe.amount,
            fee.amount_in_for_quote + fee.total_fee_debit + q.settlement_rounding.total()
        );
        if let Ok(ref control) = ordinary {
            assert_eq!(q.start_price_e18, control.quote.start_price_e18);
            if fee.maturity_debit == 0 && fee.spot_fills == Default::default() {
                assert_eq!(q.amount_out, control.quote.amount_out);
            }
        }
        let input = probe.asset_in;
        let (cash_in, cash_out) = (
            live.side(input).reserves.cash_reserve,
            live.side(input.opposite()).reserves.cash_reserve,
        );
        let receipt = trade
            .finalize_state(&mut live, slot, 0, ProtocolAuctionSplit::default())
            .unwrap_or_else(|e| panic!("prepared {probe:?} could not settle: {e:?}"));
        let paid = |asset| {
            if asset == MarketAsset::Base {
                receipt.quote_rebalance.protocol_paid
            } else {
                receipt.base_rebalance.protocol_paid
            }
        };
        assert_eq!(
            live.side(input).reserves.cash_reserve + paid(input),
            cash_in + fee.reserve_input_credit - fee.retained_surcharge
        );
        assert_eq!(
            live.side(input.opposite()).reserves.cash_reserve + paid(input.opposite()) + q.gross_amount_out,
            cash_out
        );
        live.assert_market_invariants().unwrap();
    }
    ordinary.map(|prepared| Q {
        slot,
        out: prepared.quote.amount_out,
        net: prepared.quote.fee.amount_in_for_quote,
        fee: prepared.quote.fee.total_fee_debit,
        base_fee: prepared.quote.fee.base_fee_debit,
        volatility: prepared.quote.fee.volatility_surcharge_debit,
        divergence: prepared.quote.fee.divergence_surcharge_debit,
        bonus: prepared.quote.recovery.bonus_output,
        rounding: prepared.quote.settlement_rounding.total(),
    })
}

include!("price_charges.rs");

/// A separate observation of economic depth. Preserve the gross test as the
/// default. In the second run require an actual executable pair at identical
/// fee-adjusted input, excluding only the explicitly booked recovery payout.
/// No spot approximation for an atom, no increase in tolerance, no silent skip.
fn same_net(before: &Market, after: &Market, probe: Probe, b: Q, a: Q) -> (Q, Q) {
    if std::env::var("PI_EQUAL_NET").as_deref() != Ok("1") {
        return (b, a);
    }
    let target = b.net.min(a.net);
    let reprice = |market: &Market, mut value: Q| {
        let mut request = probe;
        let (mut low, mut high) = (target, request.amount);
        // Integer bisection over all u64 input amounts. Accept only a witnessed
        // exact match. Even if the fee schedule is discontinuous, never infer one.
        for _ in 0..=64 {
            assert_eq!(request.amount, value.net + value.fee + value.rounding);
            if value.net == target {
                value.out = value.out.checked_sub(value.bonus).expect("bonus exceeds output");
                value.rounding = 0; // net is now identical, so no extra rounding allowance
                return value;
            }
            if value.net > target {
                high = request.amount - 1;
            } else {
                low = request.amount + 1;
            }
            if low > high {
                break;
            }
            request.amount = low + (high - low) / 2;
            value = quote(market, value.slot, request).expect("no executable matching quote");
        }
        panic!("no exact common input for {probe:?}: {b:?} vs {a:?}");
    };
    (reprice(before, b), reprice(after, a))
}

fn quotes(m: &Market, slot: u64, probes: &[Probe]) -> Vec<Option<Q>> {
    probes.iter().map(|probe| quote(m, slot, *probe)).collect()
}

// ---------------------------------------------------------------------------
// Allowances: derived from the transitions' own rounding (see the doc,
// "Rounding allowance").
// ---------------------------------------------------------------------------

/// Per-axis allowance on the priced point, in curve coordinates (nad).
#[derive(Clone, Copy, Debug, Default)]
struct Allowance {
    base_nad: u128,
    quote_nad: u128,
}

impl Allowance {
    const EXACT: Self = Self { base_nad: 0, quote_nad: 0 };

    /// `base` and `quote` whole-atom rounding steps plus `nad` sub-atom
    /// floors on each axis.
    fn steps(m: &Market, base: u128, quote: u128, nad: u128) -> Self {
        Self {
            base_nad: base * atom_nad(m, MarketAsset::Base) + nad,
            quote_nad: quote * atom_nad(m, MarketAsset::Quote) + nad,
        }
    }

    fn is_exact(self) -> bool {
        self.base_nad == 0 && self.quote_nad == 0
    }
}

/// The spot of every shape at a fixed center is a function of the reserve
/// ratio whose elasticity is at most one (the ratio of a sum of
/// constant-product positions moves at least as fast as the price), so a
/// point error of (dx, dy) moves the price by at most dx/x + dy/y, plus the
/// floors of the spot read itself (two units).
fn price_tolerance(price: u128, point: &ConcentratedCurvePoint, allow: Allowance) -> u128 {
    if allow.is_exact() {
        return 2;
    }
    let relative = allow.base_nad as f64 / point.base_reserve.max(1) as f64
        + allow.quote_nad as f64 / point.quote_reserve.max(1) as f64;
    (price as f64 * relative).ceil() as u128 + 2
}

/// A trade's output moves by at most the output-axis error plus the input-axis
/// error at the start price, plus one atom of the output floor.
fn quote_tolerance(m: &Market, v: &View, probe: Probe, allow: Allowance) -> u64 {
    if allow.is_exact() {
        return 0;
    }
    let spot = v.spot.unwrap();
    let (in_nad, out_nad, price, out_asset) = match probe.asset_in {
        MarketAsset::Base => (allow.base_nad, allow.quote_nad, spot.base_e18, MarketAsset::Quote),
        MarketAsset::Quote => (allow.quote_nad, allow.base_nad, spot.quote_e18, MarketAsset::Base),
    };
    let moved_nad = out_nad as f64 + in_nad as f64 * price as f64 / PRICE_SCALE as f64;
    (moved_nad / atom_nad(m, out_asset) as f64).ceil() as u64 + 1
}

// ---------------------------------------------------------------------------
// Frame checks
// ---------------------------------------------------------------------------

/// The largest deviation each family showed, for the report.
#[derive(Default)]
struct Ledger {
    // Paired, disappeared, appeared, neither. Track availability separately from price.
    probes: std::collections::BTreeMap<String, [usize; 4]>,
    rows: std::collections::BTreeMap<String, (u64, u128, u128, u128)>,
}

impl Ledger {
    fn record(&mut self, family: &str, base_atoms: u128, quote_atoms: u128, price_units: u128) {
        let row = self.rows.entry(family.to_string()).or_default();
        row.0 += 1;
        row.1 = row.1.max(base_atoms);
        row.2 = row.2.max(quote_atoms);
        row.3 = row.3.max(price_units);
    }

    fn print(&self, title: &str) {
        for (op, counts) in &self.probes {
            println!("{title} {op} quotes [paired, lost, gained, neither] {counts:?}");
        }
        println!("{title}: family, runs, max |d base| atoms, max |d quote| atoms, max |d spot| e18 units");
        for (family, (runs, b, q, p)) in &self.rows {
            println!("  {family:<28} {runs:>5} {b:>8} {q:>8} {p:>12}");
        }
    }
}

fn assert_curve_function_kept(label: &str, before: &View, after: &View) {
    assert_eq!(before.center, after.center, "{label}: the center moved");
    assert_eq!(before.params, after.params, "{label}: the shape changed");
    assert_eq!(before.oracle_price, after.oracle_price, "{label}: the oracle report changed");
}

fn spot_moved(before: &View, after: &View) -> u128 {
    match (before.spot, after.spot) {
        (Some(b), Some(a)) => b.base_e18.abs_diff(a.base_e18),
        _ => 0,
    }
}

fn assert_price_kept(label: &str, before: &View, after: &View, allow: Allowance) {
    let (Some(b), Some(a)) = (before.spot, after.spot) else {
        panic!("{label}: a live curve lost its price: {:?} -> {:?}", before.spot, after.spot);
    };
    // A transition that refits the curve reads its spot off another fit of
    // the same ray (a swap stores its quote's cache; a loss shrinks the
    // point): the solver's rounding, `REFIT_E18` (measured).
    let refit = |price: u128| if after.cache == before.cache { 0 } else { crate::math::mul_div_ceil_u128(price, REFIT_E18, PRICE_SCALE).unwrap() };
    let tol = price_tolerance(b.base_e18, &before.point, allow).max(refit(b.base_e18));
    assert!(b.base_e18.abs_diff(a.base_e18) <= tol, "{label}: base spot {} -> {} (allowance {tol})", b.base_e18, a.base_e18);
    let tol = price_tolerance(b.quote_e18, &before.point, allow).max(refit(b.quote_e18));
    assert!(b.quote_e18.abs_diff(a.quote_e18) <= tol, "{label}: quote spot {} -> {} (allowance {tol})", b.quote_e18, a.quote_e18);
}

/// Accounting only: priced point, curve function and quotes kept.
#[allow(clippy::too_many_arguments)]
fn assert_neutral(
    op: Option<Op>,
    label: &str,
    ledger: &mut Ledger,
    family: &str,
    before_m: &Market,
    after_m: &Market,
    before: &View,
    after: &View,
    probes: &[Probe],
    qb: &[Option<Q>],
    qa: &[Option<Q>],
    allow: Allowance,
) {
    if before.wiped || !before.initialized {
        return;
    }
    let (db, dq) = (
        before.point.base_reserve.abs_diff(after.point.base_reserve),
        before.point.quote_reserve.abs_diff(after.point.quote_reserve),
    );
    ledger.record(
        family,
        db.div_ceil(atom_nad(before_m, MarketAsset::Base)),
        dq.div_ceil(atom_nad(before_m, MarketAsset::Quote)),
        spot_moved(before, after),
    );
    assert!(db <= allow.base_nad, "{label}: base coordinate {} -> {} (allowance {})", before.point.base_reserve, after.point.base_reserve, allow.base_nad);
    assert!(dq <= allow.quote_nad, "{label}: quote coordinate {} -> {} (allowance {})", before.point.quote_reserve, after.point.quote_reserve, allow.quote_nad);
    assert_curve_function_kept(label, before, after);
    assert_price_kept(label, before, after, allow);
    assert_quotes(op, label, before_m, after_m, before, probes, qb, qa, allow, QuoteRule::Kept);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuoteRule {
    /// Every quote within the allowance of its value before.
    Kept,
    /// No quote grows beyond the allowance (losses, exits).
    NoGrowth,
    /// No quote shrinks beyond the allowance (deposits).
    NoShrink,
}

/// A quote that fails after the transition but not before is a cash limit,
/// not a price change, only if its output now exceeds the output side's cash.
#[allow(clippy::too_many_arguments)]
fn assert_quotes(
    op: Option<Op>,
    label: &str,
    before_m: &Market,
    after_m: &Market,
    before: &View,
    probes: &[Probe],
    qb: &[Option<Q>],
    qa: &[Option<Q>],
    allow: Allowance,
    rule: QuoteRule,
) {
    let refit = before_m.amm.concentrated_curve_cache != after_m.amm.concentrated_curve_cache;
    for ((probe, b), a) in probes.iter().zip(qb).zip(qa) {
        let tol = quote_tolerance(before_m, before, *probe, allow);
        // Another fit of the same point reads the curve within `REFIT_E18`.
        let tol = match (refit, b) {
            (true, Some(b)) => tol + crate::math::mul_div_ceil_u128(u128::from(b.out), REFIT_E18, PRICE_SCALE).unwrap() as u64 + 1,
            _ => tol,
        };
        match (b, a) {
            (Some(b), Some(a)) => {
                let (b, a) = same_net(before_m, after_m, *probe, *b, *a);
                // A different settlement rounding charged first changes what
                // is traded by that many input atoms.
                let (qb_r, qa_r) = (b.rounding, a.rounding);
                let tol = tol + rounding_tolerance(before_m, before, *probe, b.rounding.abs_diff(a.rounding));
                // A share move changes depth, and a guided quote certifies
                // closer to or further from its exact output at another depth.
                let tol = if rule == QuoteRule::Kept { tol } else { tol + certificate_tolerance(before_m, before, *probe) };
                let legs = (b, a);
                let (b, a) = (b.out, a.out);
                let ok = match rule {
                    QuoteRule::Kept => b.abs_diff(a) <= tol,
                    QuoteRule::NoGrowth => a <= b + tol,
                    QuoteRule::NoShrink => a + tol >= b,
                };
                let mut accepted = ok;
                if !ok && rule == QuoteRule::Kept && op == Some(Op::DirectBurn) && verify_charges()
                    && guided_charge(before_m,after_m,*probe,legs.0,legs.1,tol) {
                    let (q,r) = legs;
                    assert!(!guided_charge(before_m,after_m,*probe,q,Q { out: r.out ^ 1, ..r },tol));
                    assert!(!guided_charge(before_m,after_m,*probe,q,Q { bonus: 1, ..r },tol));
                    assert!(!guided_charge(before_m,after_m,*probe,q,Q { rounding: r.rounding ^ 1, ..r },tol));
                    eprintln!("VERIFIED settlement, 3 controls passed: {label} {probe:?} {q:?} -> {r:?}");
                    accepted = true;
                }
                assert!(accepted, "{label}: {probe:?} quoted {b} -> {a} ({rule:?}, {legs:?}, allowance {tol}, rounding {:?} -> {:?})\n before {}\n after  {}", qb_r, qa_r, detail(before_m), detail(after_m));
            }
            (Some(b), None) => {
                let cash = after_m.side(probe.asset_in.opposite()).reserves.cash_reserve;
                assert!(
                    rule == QuoteRule::NoGrowth || b.out + tol >= cash,
                    "{label}: {probe:?} quoted {b:?} before and nothing after, with {cash} cash"
                );
            }
            (None, Some(a)) => {
                let cash = before_m.side(probe.asset_in.opposite()).reserves.cash_reserve;
                assert!(
                    rule == QuoteRule::NoShrink || a.out + tol >= cash,
                    "{label}: {probe:?} quoted nothing before and {a:?} after, with {cash} cash before"
                );
            }
            (None, None) => {}
        }
    }
}

/// `atoms` more or fewer input atoms traded, valued at the start price in
/// output atoms, plus one atom of the output floor.
fn rounding_tolerance(m: &Market, v: &View, probe: Probe, atoms: u64) -> u64 {
    if atoms == 0 {
        return 0;
    }
    let spot = v.spot.unwrap();
    let (price, out_asset) = match probe.asset_in {
        MarketAsset::Base => (spot.base_e18, MarketAsset::Quote),
        MarketAsset::Quote => (spot.quote_e18, MarketAsset::Base),
    };
    let in_nad = atoms as f64 * atom_nad(m, probe.asset_in) as f64;
    (in_nad * price as f64 / PRICE_SCALE as f64 / atom_nad(m, out_asset) as f64).ceil() as u64 + 1
}

/// Losses: the price is kept, the priced point is the point before scaled
/// down its own ray (never up), and no quote grows, within `slack`
/// (`point_slack`).
#[allow(clippy::too_many_arguments)]
fn assert_loss(
    op: Option<Op>,
    label: &str,
    ledger: &mut Ledger,
    family: &str,
    before_m: &Market,
    after_m: &Market,
    kept: &View,
    after: &View,
    probes: &[Probe],
    qb: &[Option<Q>],
    qa: &[Option<Q>],
) {
    if after.wiped {
        // No price exists after a deficit; `a_wiped_market_keeps_its_last_observation`
        // checks what must hold instead.
        return;
    }
    let slack = point_slack(if after_m.has_active_hlp() || after_m.base_hlp_vault.srlp_shares > 0 || after_m.quote_hlp_vault.srlp_shares > 0 { after_m } else { before_m }, kept);
    let (b, a) = (kept.point, after.point);
    ledger.record(
        family,
        a.base_reserve.saturating_sub(b.base_reserve).div_ceil(atom_nad(before_m, MarketAsset::Base)),
        a.quote_reserve.saturating_sub(b.quote_reserve).div_ceil(atom_nad(before_m, MarketAsset::Quote)),
        spot_moved(kept, after),
    );
    // Never scaled up: both coordinates at most their value before.
    assert!(
        a.base_reserve <= b.base_reserve + slack.base_nad && a.quote_reserve <= b.quote_reserve + slack.quote_nad,
        "{label}: point grew {b:?} -> {a:?} (slack {slack:?})"
    );
    // On the same ray: `within_inventory` keeps one axis at the inventory and
    // floors the other, `floor(y · x' / x)`, so one of the two coordinates is
    // the other's floored image (one nad), within the slack.
    assert!(on_ray(&b, &a, slack), "{label}: left its price ray: {b:?} -> {a:?} (slack {slack:?})");
    assert_curve_function_kept(label, kept, after);
    assert_price_kept(label, kept, after, slack);
    assert_eq!(probes.len(), qb.len());
    assert_eq!(qb.len(), qa.len());
    let counts = ledger.probes.entry(family.to_string()).or_default();
    for ((probe, b), a) in probes.iter().zip(qb).zip(qa) {
        counts[2 * usize::from(b.is_none()) + usize::from(a.is_none())] += 1;
        if let (Some(was), None) = (b, a) {
            let cash = after_m.side(probe.asset_in.opposite()).reserves.cash_reserve;
            let reason = quote_result(after_m, was.slot, *probe).unwrap_err();
            eprintln!("lost quote {label} {probe:?}, previously {}, cash {cash}, reason {reason:?}", was.out);
            // A positive net quote with spare cash and no vault rebuild on
            // either side cannot disappear after a native loss at the same point.
            if !before_m.has_active_hlp()
                && !after_m.has_active_hlp()
                && before_m.oracle.policy.lambda_bps == 0
                && kept.point == after.point
                && cash > was.out
                && was.out > 0
            {
                panic!("{label} lost a funded native quote {probe:?}: {was:?}");
            }
        }
    }
    assert_no_quote_growth(op, label, before_m, after_m, kept, probes, qb, qa, slack);
}

/// What a kept point may differ by. Without hLP vaults `within_inventory`
/// is exact up to its one floored nad. With vaults, the vault rebuild
/// (`ConcentratedHlpTransition::consume`) settles each vault's srLP shares,
/// debt and live legs in whole atoms, and the ordinary point is the inventory
/// less those claims: it can land up to one atom of either asset away. An hLP
/// entry or exit settles both legs: on the target axis the holder's payout
/// (or charge) and the vault's claim on the burned shares each round to an
/// atom, on the borrowed axis the debt share rounds up; what they leave stays
/// in the pool. On each axis that is three atoms of that asset plus two atoms
/// of the other at the mark.
fn point_slack(m: &Market, v: &View) -> Allowance {
    let vaults = m.has_active_hlp()
        || m.base_hlp_vault.srlp_shares > 0
        || m.quote_hlp_vault.srlp_shares > 0
        || m.amm.frozen_hlp_mask != 0;
    if !vaults {
        return Allowance { base_nad: 1, quote_nad: 1 };
    }
    let spot = v.spot.unwrap();
    let (base_atom, quote_atom) = (atom_nad(m, MarketAsset::Base), atom_nad(m, MarketAsset::Quote));
    Allowance {
        base_nad: 3 * base_atom + crate::math::mul_div_ceil_u128(2 * quote_atom, spot.quote_e18, PRICE_SCALE).unwrap() + 1,
        quote_nad: 3 * quote_atom + crate::math::mul_div_ceil_u128(2 * base_atom, spot.base_e18, PRICE_SCALE).unwrap() + 1,
    }
}

/// `a` is `b` scaled down its price ray, up to the floor of the scaled
/// coordinate on either axis and the slack.
fn on_ray(b: &ConcentratedCurvePoint, a: &ConcentratedCurvePoint, slack: Allowance) -> bool {
    if a == b {
        return true;
    }
    // Each axis may be off by its slack, so measured on one axis the distance
    // from the ray is at most that axis' slack plus the other's at the ratio.
    let quote_image = crate::math::mul_div_u128(b.quote_reserve, a.base_reserve, b.base_reserve).unwrap();
    let base_image = crate::math::mul_div_u128(b.base_reserve, a.quote_reserve, b.quote_reserve).unwrap();
    let quote_slack = slack.quote_nad + crate::math::mul_div_ceil_u128(slack.base_nad, b.quote_reserve, b.base_reserve).unwrap();
    let base_slack = slack.base_nad + crate::math::mul_div_ceil_u128(slack.quote_nad, b.base_reserve, b.quote_reserve).unwrap();
    a.quote_reserve.abs_diff(quote_image) <= quote_slack || a.base_reserve.abs_diff(base_image) <= base_slack
}

// ---------------------------------------------------------------------------
// Random valid markets
// ---------------------------------------------------------------------------

/// (peak amplification, core half width, fade width)
const SHAPES: [(u64, u16, u16); 4] = [(1, 0, 0), (4, 100, 400), (50, 10, 40), (500, 10, 40)];
const DECIMALS: [(u8, u8); 4] = [(6, 6), (9, 6), (6, 9), (8, 6)];

#[derive(Clone)]
struct Case {
    label: String,
    m: Market,
    slot: u64,
    borrows: Vec<(BorrowPosition, MarketAsset)>,
    positions: Vec<LeveragePosition>,
}

/// The value of `amount` atoms of `from` in atoms of the other asset at the
/// current spot.
fn other_side_atoms(m: &Market, from: MarketAsset, amount: u64) -> u64 {
    let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
    let nad = m.normalize_amount(u128::from(amount), m.side(from).asset_decimals).unwrap() as f64;
    let price = match from {
        MarketAsset::Base => spot.base_e18,
        MarketAsset::Quote => spot.quote_e18,
    } as f64
        / PRICE_SCALE as f64;
    (nad * price / atom_nad(m, from.opposite()) as f64) as u64
}

pub(super) fn guide(m: &mut Market, lambda_bps: u16) {
    let price = m.current_concentrated_spot_price_e18().unwrap().unwrap();
    m.oracle.policy = OraclePolicy { lambda_bps, adjustment_cap_nad: 2 * NAD, ..OraclePolicy::default() };
    m.oracle.runtime =
        RuntimePricing::bind(m.oracle.policy, OracleObservation { price_e18: price, ..OracleObservation::default() });
    m.checkpoint_oracle_risk_depth(false).unwrap();
    m.refresh_risk().unwrap();
}

/// A random market: decimals, size and price, shape, fees, oracle weight,
/// hLP vaults, public loans, leverage positions, an earlier write-off (an
/// unpriced remainder) and elapsed interest.
fn random_case(rng: &mut StdRng, index: usize) -> Option<Case> {
    let (bd, qd) = DECIMALS[rng.gen_range(0..DECIMALS.len())];
    let shape = rng.gen_range(0..SHAPES.len());
    let (amplification, core, fade) = SHAPES[shape];
    let base_tokens = 10_u64.pow(rng.gen_range(3..8));
    let price = [0.001_f64, 0.05, 1.0, 3.7, 250.0][rng.gen_range(0..5)];
    let quote_tokens = ((base_tokens as f64) * price).max(1_000.0) as u64;
    let base = base_tokens.checked_mul(10_u64.pow(u32::from(bd)))?;
    let quote = quote_tokens.checked_mul(10_u64.pow(u32::from(qd)))?;
    // A concentrated shape needs a center controller and the minimum
    // concentrated base fee (`MarketConfig::validate`).
    let fee_bps = [0_u16, 1, 30, 100][rng.gen_range(0..4)].max(if amplification > 1 { crate::constants::MIN_CONCENTRATED_SWAP_FEE_BPS } else { 0 });
    let dynamic = rng.gen_bool(0.4);
    let lambda = [0_u16, 0, 5_000, 9_990][rng.gen_range(0..4)];
    let controller = amplification > 1;
    let hlp = [(0_u64, 0_u64), (0, 0), (1_000, 0), (0, 1_000), (1_500, 1_500)][rng.gen_range(0..5)];
    let label = format!(
        "case {index}: {bd}/{qd} {base_tokens}x{quote_tokens} amp {amplification} fee {fee_bps} dyn {dynamic} lambda {lambda} ctl {controller} hlp {hlp:?}"
    );

    let mut m = test_market(base, quote);
    m.base_side.asset_decimals = bd;
    m.quote_side.asset_decimals = qd;
    m.config.swap_fee_bps = fee_bps;
    m.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: core,
        fade_width_bps: fade,
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        divergence_fee_coefficient_nad: if dynamic { 10 * NAD } else { 0 },
        volatility_fee_coefficient_nad: if dynamic { NAD / 10 } else { 0 },
        adjustment_step_nad: if controller { NAD / 100 } else { 0 },
        ..AmmConfig::default()
    };
    *m.amm = AmmState::default();
    m.risk = Risk::default();
    m.prepare_amm_for_swap(0).ok()?;
    m.refresh_risk().ok()?;
    m.synchronize_tranche_income();
    m.config.target_hlp_leverage_bps = 20_000;
    m.config.settlement_divergence_bps = 10_000;
    m.config.ema_half_life_ms = MIN_HALF_LIFE_MS;
    m.config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS;
    m.config.curve_depth_ema_half_life_ms = MIN_HALF_LIFE_MS;
    m.config.global_health_contribution_cap_bps = 15_000;
    m.config.validate().ok()?;
    if lambda > 0 {
        guide(&mut m, lambda);
    }
    for (asset, bps) in [(MarketAsset::Base, hlp.0), (MarketAsset::Quote, hlp.1)] {
        if bps > 0 {
            let amount = m.side(asset).reserves.cash_reserve / 10_000 * bps;
            m.deposit_hlp_backing(asset, amount).ok()?;
            m.finalize_amm_transition_and_observe_risk(0).ok()?;
        }
    }
    let mut case = Case { label, m, slot: 1, borrows: Vec::new(), positions: Vec::new() };

    // Public loans against three times their value in collateral.
    for _ in 0..rng.gen_range(0..3) {
        let asset = if rng.gen_bool(0.5) { MarketAsset::Base } else { MarketAsset::Quote };
        let amount = case.m.side(asset).reserves.cash_reserve / 1_000 * rng.gen_range(5..150);
        if amount == 0 {
            continue;
        }
        let collateral = other_side_atoms(&case.m, asset, amount).saturating_mul(3).max(1);
        let mut trial = case.m.clone();
        let mut position = BorrowPosition::default();
        position.clear_liquidation_auction();
        let ok = trial.deposit_collateral(&mut position, asset.opposite(), collateral).is_ok()
            && trial.borrow(&mut position, asset, amount, 0, case.slot).is_ok()
            && trial.finalize_amm_transition(case.slot).is_ok()
            && trial.refresh_risk_at_slot(case.slot).is_ok();
        if ok {
            case.m = trial;
            case.borrows.push((position, asset));
        }
    }
    // Leverage positions, healthy (collateral worth twice the debt).
    for _ in 0..rng.gen_range(0..3) {
        let debt_asset = if rng.gen_bool(0.5) { MarketAsset::Base } else { MarketAsset::Quote };
        let debt = case.m.side(debt_asset).reserves.cash_reserve / 1_000 * rng.gen_range(5..100);
        let collateral = other_side_atoms(&case.m, debt_asset, debt).saturating_mul(2);
        if debt == 0 || collateral == 0 {
            continue;
        }
        let Some(position) = try_seed_position(&mut case.m, debt_asset, debt, collateral) else { continue };
        case.m.refresh_risk_at_slot(case.slot).ok()?;
        case.positions.push(position);
    }
    // An earlier honest write-off leaves an unpriced remainder.
    if rng.gen_bool(0.35) {
        let debt_asset = if rng.gen_bool(0.5) { MarketAsset::Base } else { MarketAsset::Quote };
        let debt = case.m.side(debt_asset).reserves.cash_reserve / 100 * rng.gen_range(5..30);
        let collateral = (other_side_atoms(&case.m, debt_asset, debt) as f64 * 0.95) as u64;
        if debt > 0 && collateral > 0 {
            let mut trial = case.m.clone();
            if let Some(mut position) = try_seed_position(&mut trial, debt_asset, debt, collateral) {
                next_slot_principal(&mut trial);
                if trial.refresh_risk_at_slot(case.slot).is_ok() && emergency_at(&mut trial, &mut position, debt_asset, case.slot).is_ok() {
                    case.m = trial;
                    case.label.push_str(" +loss");
                }
            }
        }
    }
    // Elapsed interest.
    if rng.gen_bool(0.5) {
        case.slot += rng.gen_range(1_000..2_000_000);
        case.m.accrue_interest_to_slot(case.slot).ok()?;
        case.m.update_at_slot(case.slot).ok()?;
    }
    next_slot_principal(&mut case.m);
    case.m.assert_market_invariants().ok()?;
    case.m.assert_interest_ledgers().ok()?;
    Some(case)
}

/// Interest recognition writes off share-burn drift of an atom or two
/// (`recognize`: "A decrease (an atom or two of share-burn drift) is written
/// off like any other unpaid interest") without a kept point, so a family
/// that recognizes interest may move the priced point by two atoms of each
/// asset; every other accounting family is exact.
fn drift(m: &Market) -> Allowance {
    Allowance::steps(m, 2, 2, 0)
}

/// `seeded_position` and the recognition the borrow kernel takes right
/// after it: debt-share rounding can put new debt an atom above its
/// principal, and an unrecognized atom would sit in the curve reserve
/// (`Market::borrow_with_market_fees`, "Share rounding can put new debt an
/// atom above its principal"). Snapshots taken between the two would read a
/// point the program never leaves.
fn seed_position(m: &mut Market, debt_asset: MarketAsset, debt: u64, collateral: u64) -> LeveragePosition {
    let position = seeded_position(m, debt_asset, debt, collateral);
    m.recognize_interest(debt_asset).unwrap();
    position
}

/// `seed_position` where the fixture can stamp its margin terms (a leverage
/// reference depth on the collateral side), else `None`.
fn try_seed_position(m: &mut Market, debt_asset: MarketAsset, debt: u64, collateral: u64) -> Option<LeveragePosition> {
    if !m.leverage_reference_depth(debt_asset.opposite()).is_ok_and(|depth| depth > 0)
        || m.side(debt_asset).reserves.cash_reserve < debt
    {
        return None;
    }
    Some(seed_position(m, debt_asset, debt, collateral))
}

/// A fresh invocation's oracle runtime (`quote`): clones share the bound
/// context's curve memo, which a certified guided quote can read.
fn fresh_runtime(m: &mut Market) {
    if m.oracle.policy.lambda_bps > 0 {
        if let Ok(observation) = m.oracle.runtime.observation() {
            m.oracle.runtime = RuntimePricing::bind(m.oracle.policy, observation);
        }
    }
}

/// The cases a property runs on, from one seed.
fn random_cases(salt: u64) -> Vec<Case> {
    let mut rng = StdRng::seed_from_u64(seed() ^ salt);
    let mut out = Vec::new();
    let mut tries = 0;
    while out.len() < cases() && tries < cases() * 20 {
        tries += 1;
        if let Some(case) = random_case(&mut rng, tries) {
            out.push(case);
        }
    }
    assert!(out.len() >= cases() / 2, "only {} valid markets from {tries} tries", out.len());
    out
}

// ---------------------------------------------------------------------------
// Transitions, each as its instruction composes it (custody CPIs and the
// oracle read aside; the native report binding is a no-op).
// ---------------------------------------------------------------------------

/// The slot's first operation: the ramp attempt and the controller decision
/// every swap-like instruction takes first (`prepare_amm_for_swap`,
/// `advance_one_amm_controller_target`). Both are authorized movers with
/// their own tests; taking them first leaves the transition under test alone.
fn touch(m: &mut Market, slot: u64) {
    if m.amm.initialized && !m.curve_wiped() {
        let _ = m.prepare_amm_for_swap(slot);
        let _ = m.advance_one_amm_controller_target(slot);
    }
}

fn emergency_at(m: &mut Market, position: &mut LeveragePosition, debt_asset: MarketAsset, slot: u64) -> Result<u64> {
    let collateral = position.collateral_amount;
    let mut prepared = m.prepare_emergency_liquidation(
        &LiquidationPositionRef::Leverage(position),
        debt_asset,
        collateral,
        true,
        fee(),
        fee(),
        fee(),
        120,
        slot,
        0,
    )?;
    let reward = prepared.quote.reward_credit;
    m.apply_emergency_liquidation(
        &mut LiquidationPositionMut::Leverage(position),
        debt_asset,
        &mut prepared,
        slot,
        0,
        ProtocolAuctionSplit::default(),
    )?;
    Ok(reward)
}

fn flash_external_at(m: &mut Market, position: &mut LeveragePosition, debt_asset: MarketAsset, slot: u64) -> Result<()> {
    let q = m.quote_flash_liquidation(&LiquidationPositionRef::Leverage(position), debt_asset, 0, true, fee(), fee(), fee())?;
    let allocation =
        m.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(position), debt_asset, q.debt_shares_to_burn)?;
    m.settle_flash_recovery(
        &mut LiquidationPositionMut::Leverage(position),
        debt_asset,
        allocation,
        q.collateral_debit,
        q.repayment,
        true,
        slot,
    )?;
    Ok(())
}

/// What a transition promises about price and depth.
enum Frame {
    /// Accounting only, within the allowance.
    Neutral(Allowance),
    /// srLP or hLP entry/exit: price kept within the allowance; the priced
    /// point scales with the ordinary shares; quotes may only grow (entry)
    /// or shrink (exit).
    ShareMove { allow: Allowance, entry: bool, owners_before: u64 },
    /// A write-off, close or rescue: the market right before it (`kept`; a
    /// fixture may have seeded the position after the snapshot) keeps its
    /// point, shrunk down its ray.
    Loss(Box<Market>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Accrue,
    Borrow,
    Repay,
    DepositCollateral,
    WithdrawCollateral,
    ClaimInterest,
    BookProtocol,
    FundSeed,
    RepayLeverage,
    AddMargin,
    DirectBurn,
    Outflow,
    AddLiquidity,
    RemoveLiquidity,
    HlpDeposit,
    HlpWithdraw,
    Emergency,
    ExternalFlash,
}

const NEUTRAL_OPS: [Op; 12] = [
    Op::Accrue,
    Op::Borrow,
    Op::Repay,
    Op::DepositCollateral,
    Op::WithdrawCollateral,
    Op::ClaimInterest,
    Op::BookProtocol,
    Op::FundSeed,
    Op::RepayLeverage,
    Op::AddMargin,
    Op::DirectBurn,
    Op::Outflow,
];
const SHARE_OPS: [Op; 4] = [Op::AddLiquidity, Op::RemoveLiquidity, Op::HlpDeposit, Op::HlpWithdraw];
const LOSS_OPS: [Op; 2] = [Op::Emergency, Op::ExternalFlash];

/// Apply `op` to `m` at `slot`. `None`: refused (or nothing to act on), and
/// `m` must be discarded.
fn apply(op: Op, c: &mut Case, m: &mut Market, slot: u64, rng: &mut StdRng) -> Option<Frame> {
    let pick = |rng: &mut StdRng| if rng.gen_bool(0.5) { MarketAsset::Base } else { MarketAsset::Quote };
    match op {
        Op::Accrue => {
            // accrue_market_interest: accrual and the protocol booking.
            m.accrue_interest_to_slot(slot).ok()?;
            m.book_protocol_interest(ProtocolAuctionSplit::default()).ok()?;
            Some(Frame::Neutral(drift(m)))
        }
        Op::Borrow => {
            // borrow.rs: accrue, update, borrow, finalize_amm_transition, refresh_risk.
            if c.borrows.is_empty() {
                return None;
            }
            let i = rng.gen_range(0..c.borrows.len());
            let asset = c.borrows[i].1;
            let amount = (m.side(asset).reserves.cash_reserve / 1_000 * rng.gen_range(1..20)).max(1);
            m.update_at_slot(slot).ok()?;
            let mut position = c.borrows[i].0.clone();
            m.borrow(&mut position, asset, amount, 0, slot).ok()?;
            m.finalize_amm_transition(slot).ok()?;
            m.refresh_risk_at_slot(slot).ok()?;
            c.borrows[i].0 = position;
            Some(Frame::Neutral(drift(m)))
        }
        Op::Repay => {
            if c.borrows.is_empty() {
                return None;
            }
            let i = rng.gen_range(0..c.borrows.len());
            let asset = c.borrows[i].1;
            m.update_at_slot(slot).ok()?;
            let mut position = c.borrows[i].0.clone();
            let debt = match asset {
                MarketAsset::Base => position.fixed_base_debt(&m.debt).ok()?,
                MarketAsset::Quote => position.fixed_quote_debt(&m.debt).ok()?,
            };
            let want = u64::try_from(debt).ok()?.saturating_mul(rng.gen_range(1..=10)) / 10;
            let credit = m.fixed_repayment_for_max(&position, asset, want.max(1)).ok()?.cash_repaid;
            if credit == 0 {
                return None;
            }
            m.repay_with_finalization_and_fee(&mut position, asset, credit, fee(), Some(slot)).ok()?;
            c.borrows[i].0 = position;
            Some(Frame::Neutral(drift(m)))
        }
        Op::DepositCollateral | Op::WithdrawCollateral => {
            if c.borrows.is_empty() {
                return None;
            }
            let i = rng.gen_range(0..c.borrows.len());
            let asset = c.borrows[i].1.opposite();
            m.update_at_slot(slot).ok()?;
            let mut position = c.borrows[i].0.clone();
            let held = position.collateral(asset);
            if op == Op::DepositCollateral {
                m.deposit_collateral_with_fee(&mut position, asset, (held / 10).max(1), fee()).ok()?;
            } else {
                m.withdraw_collateral_with_fee(&mut position, asset, (held / 20).max(1), fee(), 0).ok()?;
            }
            c.borrows[i].0 = position;
            Some(Frame::Neutral(Allowance::EXACT))
        }
        Op::ClaimInterest => {
            // harvest / operator revenue: credited interest paid from cash.
            let asset = pick(rng);
            m.accrue_interest_to_slot(slot).ok()?;
            // Only what no operator or seed claim reserves is a holder's.
            let ledger = &m.side(asset).fees.ledger;
            let free = ledger
                .credited
                .saturating_sub(ledger.operator_claimable)
                .saturating_sub(m.side(asset).fees.junior.seed_interest_amount);
            let free = u64::try_from(free).ok()?;
            if free < 2 {
                return None;
            }
            m.side_mut(asset).pay_interest(free / 2).ok()?;
            Some(Frame::Neutral(drift(m)))
        }
        Op::BookProtocol => {
            m.book_protocol_interest(ProtocolAuctionSplit::default()).ok()?;
            Some(Frame::Neutral(Allowance::EXACT))
        }
        Op::FundSeed => {
            m.accrue_interest_to_slot(slot).ok()?;
            let asset = pick(rng);
            m.fund_junior_seed(asset).ok()?;
            Some(Frame::Neutral(drift(m)))
        }
        Op::RepayLeverage | Op::AddMargin => {
            if c.positions.is_empty() {
                return None;
            }
            let i = rng.gen_range(0..c.positions.len());
            let mut position = c.positions[i].clone();
            if position.debt_shares == 0 {
                return None;
            }
            let debt_asset = position.debt_asset().ok()?;
            let before_accrual = if op == Op::RepayLeverage { m.integrated_curve_state_nad().ok() } else { None };
            m.accrue_interest_to_slot(slot).ok()?;
            m.prepare_leverage_margin_operation(slot).ok()?;
            let debt = u64::try_from(Debt::shares_to_debt(position.debt_shares, match debt_asset {
                MarketAsset::Base => m.debt.base_borrow_index_nad,
                MarketAsset::Quote => m.debt.quote_borrow_index_nad,
            }).ok()?).ok()?;
            let credit = m
                .debt
                .isolated_repayment_for_max(debt_asset, position.debt_shares, (debt / rng.gen_range(2..10)).max(1))
                .ok()?
                .cash_repaid;
            if credit == 0 {
                return None;
            }
            if op == Op::AddMargin {
                m.add_leverage_margin(&mut position, credit, slot, fee()).ok()?;
            } else {
                m.repay_leverage_debt_from_curve(&mut position, credit, slot, before_accrual).ok()?;
            }
            c.positions[i] = position;
            Some(Frame::Neutral(drift(m)))
        }
        Op::DirectBurn => {
            // A Token-2022 burn the next instruction recognizes as forfeited.
            let live = m.base_side.shares.srlp_supply - crate::constants::MIN_LIQUIDITY - m.tranches.junior_reserve_shares
                - m.base_side.shares.forfeited_srlp_supply;
            if live < 10 {
                return None;
            }
            m.reconcile_live_srlp_supply(live - live / 50).ok()?;
            Some(Frame::Neutral(Allowance::EXACT))
        }
        Op::Outflow => {
            m.advance_outflow_to(slot).ok()?;
            Some(Frame::Neutral(Allowance::EXACT))
        }
        Op::AddLiquidity | Op::RemoveLiquidity => {
            // add_liquidity.rs / remove_liquidity.rs: the liquidity-change
            // update, the share move, finalize.
            let owners_before = view(m).owners;
            m.accrue_interest_to_slot(slot).ok()?;
            m.update_at_slot(slot).ok()?;
            let entry = op == Op::AddLiquidity;
            if entry {
                let divisor = [1_000_000_u64, 1_000, 10, 2][rng.gen_range(0..4)];
                let part = |asset| m.curve_reserve(asset).unwrap() / divisor + 2;
                let (b, q) = (part(MarketAsset::Base), part(MarketAsset::Quote));
                m.add_liquidity(b, q).ok()?;
            } else {
                let ordinary = owners_before.saturating_sub(crate::constants::MIN_LIQUIDITY);
                let shares = ordinary / 100 * [1_u64, 10, 50, 90][rng.gen_range(0..4)];
                if shares == 0 {
                    return None;
                }
                m.remove_liquidity(shares).ok()?;
            }
            m.finalize_amm_transition_and_observe_risk(slot).ok()?;
            Some(Frame::ShareMove { allow: Allowance::steps(m, 1, 1, 4), entry, owners_before })
        }
        Op::HlpDeposit | Op::HlpWithdraw => {
            // hLP entry and exit keep the price and can only shrink the
            // ordinary point (paid funding, an exit's off-ray change against
            // a stale hedge), so the frame is the kept point, not a share
            // scaling: ordinary owners do not change.
            let target = pick(rng);
            let kept = Box::new(m.clone());
            m.accrue_interest_to_slot(slot).ok()?;
            m.update_at_slot(slot).ok()?;
            let entry = op == Op::HlpDeposit;
            if entry {
                let amount = m.side(target).reserves.cash_reserve / 1_000 * rng.gen_range(1..100);
                m.deposit_single_sided(target, amount.max(1), 1).ok()?;
            } else {
                let supply = match target {
                    MarketAsset::Base => m.base_hlp_vault.hlp_supply,
                    MarketAsset::Quote => m.quote_hlp_vault.hlp_supply,
                };
                if supply == 0 {
                    return None;
                }
                let receipts = (supply / rng.gen_range(2..10)).max(1);
                // With the vaults' srLP accounts the exit settles their
                // funding first; without them it pays its own vault's funding.
                // Either way it may run while an external write-off's vault
                // rebuild is still pending (the next swap rebuilds them).
                if rng.gen_bool(0.5) {
                    m.settle_hlp_funding().ok()?;
                }
                m.withdraw_single_sided(target, receipts).ok()?;
            }
            m.finalize_amm_transition_and_observe_risk(slot).ok()?;
            assert_eq!(view(m).owners, view(&kept).owners, "an hLP move changed the ordinary owners");
            let _ = entry;
            Some(Frame::Loss(kept))
        }
        Op::Emergency | Op::ExternalFlash => {
            // A fresh insolvent leverage position (collateral worth 95% of
            // its debt at the EMA price), written off.
            // The handlers accrue and update first (AMI, UPD); both are
            // accounting only, checked here on the spot.
            let accrued_from = view(m);
            m.accrue_interest_to_slot(slot).ok()?;
            m.update_at_slot(slot).ok()?;
            let accrued = view(m);
            assert_eq!(accrued.point, accrued_from.point, "{}: accrual and update before a write-off moved the priced point", c.label);
            let debt_asset = pick(rng);
            let debt = m.side(debt_asset).reserves.cash_reserve / 100 * rng.gen_range(1..20);
            let collateral = (other_side_atoms(m, debt_asset, debt) as f64 * 0.95) as u64;
            if debt == 0 || collateral == 0 {
                return None;
            }
            let mut position = try_seed_position(m, debt_asset, debt, collateral)?;
            next_slot_principal(m);
            m.refresh_risk_at_slot(slot).ok()?;
            // The loss keeps the point it finds once the position exists.
            let kept = Box::new(m.clone());
            if op == Op::Emergency {
                emergency_at(m, &mut position, debt_asset, slot).ok()?;
            } else {
                flash_external_at(m, &mut position, debt_asset, slot).ok()?;
            }
            Some(Frame::Loss(kept))
        }
    }
}

/// Run `op` once on `c` at its slot with the frame check. Returns whether it
/// ran.
fn run(op: Op, c: &mut Case, ledger: &mut Ledger, rng: &mut StdRng) -> bool {
    let slot = c.slot;
    touch(&mut c.m, slot);
    let before = c.m.clone();
    let vb = view(&before);
    let probes = probes(&before);
    let qb = quotes(&before, slot, &probes);
    let mut m = before.clone();
    let mut scratch = c.clone();
    let Some(frame) = apply(op, &mut scratch, &mut m, slot, rng) else {
        return false;
    };
    let label = format!("{} slot {slot} {op:?}", c.label);
    m.assert_market_invariants().unwrap_or_else(|e| panic!("{label}: invariants {e:?}"));
    let va = view(&m);
    let qa = quotes(&m, slot, &probes);
    let family = format!("{op:?}");
    match frame {
        Frame::Neutral(allow) => assert_neutral(Some(op), &label, ledger, &family, &before, &m, &vb, &va, &probes, &qb, &qa, allow),
        Frame::ShareMove { allow, entry, owners_before } => {
            if !vb.wiped && vb.initialized && !va.wiped && va.initialized {
                assert_share_move(&label, ledger, &family, &before, &m, &vb, &va, &probes, &qb, &qa, allow, entry, owners_before)
            }
        }
        Frame::Loss(kept) => {
            let qk = quotes(&kept, slot, &probes);
            assert_loss(Some(op), &label, ledger, &family, &kept, &m, &view(&kept), &va, &probes, &qk, &qa)
        }
    }
    scratch.m = m;
    *c = scratch;
    true
}

/// srLP and hLP entry and exit keep the price within the allowance, and the
/// priced point scales with the ordinary shares (`scale_hlp_pricing_point`;
/// without a remainder the inventory itself scales).
#[allow(clippy::too_many_arguments)]
fn assert_share_move(
    label: &str,
    ledger: &mut Ledger,
    family: &str,
    before_m: &Market,
    after_m: &Market,
    before: &View,
    after: &View,
    probes: &[Probe],
    qb: &[Option<Q>],
    qa: &[Option<Q>],
    allow: Allowance,
    entry: bool,
    owners_before: u64,
) {
    // The point the ordinary owners hold, scaled with them
    // (`scale_hlp_pricing_point`). With an unpriced remainder the scaled
    // point is kept within the inventory left (`within_inventory`): never
    // above it and on its ray; the inventory can back less of it when hLP
    // backing, which does not scale with the owners, holds part of an axis.
    // Without a remainder or vaults the point is the inventory itself, scaled
    // by the deposit's ceiled or the exit's floored amounts (one atom per
    // axis). Beside vaults a move is priced against the ordinary book
    // (`Market::ordinary_book`), which values a vault's residual (what a loss,
    // a bucket premium or a release left it beyond its debt) at the mark, while
    // the inventory backing the point values it at the reserve ratio. Where the
    // two differ, the inventory left can back less than the owner-scaled
    // point: it is then scaled down its ray only as far as the inventory
    // requires, as with a remainder (166 base atoms at most over these random
    // markets; the stale-hedge tests below measure larger moves).
    let scale = |value: u128| crate::math::mul_div_u128(value, u128::from(after.owners), u128::from(owners_before)).unwrap();
    let expected = ConcentratedCurvePoint { base_reserve: scale(before.point.base_reserve), quote_reserve: scale(before.point.quote_reserve) };
    let vaults = before_m.has_active_hlp() || after_m.has_active_hlp() || before_m.base_hlp_vault.srlp_shares > 0 || before_m.quote_hlp_vault.srlp_shares > 0;
    let allow = if vaults { point_slack(before_m, before) } else { allow };
    let remainder = vaults
        || before_m.amm.hlp_funding_base_pricing_offset_nad != 0
        || before_m.amm.hlp_funding_quote_pricing_offset_nad != 0;
    let (db, dq) = (expected.base_reserve.abs_diff(after.point.base_reserve), expected.quote_reserve.abs_diff(after.point.quote_reserve));
    ledger.record(
        family,
        db.div_ceil(atom_nad(before_m, MarketAsset::Base)),
        dq.div_ceil(atom_nad(before_m, MarketAsset::Quote)),
        spot_moved(before, after),
    );
    if remainder {
        assert!(
            after.point.base_reserve <= expected.base_reserve + allow.base_nad && after.point.quote_reserve <= expected.quote_reserve + allow.quote_nad,
            "{label}: point {:?} above the owner-scaled {expected:?}", after.point
        );
        assert!(on_ray(&expected, &after.point, allow), "{label}: point {:?} left the owner-scaled ray {expected:?}", after.point);
        // Scaled down only as far as the inventory left requires.
        let fitted = expected.within_inventory(after.inventory).unwrap_or_default();
        assert!(
            after.point.base_reserve + allow.base_nad >= fitted.base_reserve && after.point.quote_reserve + allow.quote_nad >= fitted.quote_reserve,
            "{label}: point {:?} below the owner-scaled point fitted to the inventory {fitted:?}", after.point
        );
    } else {
        assert!(db <= allow.base_nad && dq <= allow.quote_nad, "{label}: point {:?} scaled by {}/{owners_before} is {expected:?}, got {:?} (allowance {allow:?})", before.point, after.owners, after.point);
    }
    assert_curve_function_kept(label, before, after);
    // An exit leaves a smaller point, where the same atoms weigh more.
    let smaller = View {
        point: ConcentratedCurvePoint {
            base_reserve: before.point.base_reserve.min(after.point.base_reserve),
            quote_reserve: before.point.quote_reserve.min(after.point.quote_reserve),
        },
        ..before.clone()
    };
    assert_price_kept(label, &smaller, after, allow);
    let rule = if entry { QuoteRule::NoShrink } else { QuoteRule::NoGrowth };
    assert_quotes(None, label, before_m, after_m, before, probes, qb, qa, allow, rule);
}

// ---------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------

#[test]
fn accounting_transitions_keep_price_and_quotes() {
    let mut ledger = Ledger::default();
    let mut ran = std::collections::BTreeMap::<String, usize>::new();
    let mut rng = StdRng::seed_from_u64(seed() ^ 1);
    for mut case in random_cases(1) {
        for op in NEUTRAL_OPS {
            if run(op, &mut case, &mut ledger, &mut rng) {
                *ran.entry(format!("{op:?}")).or_default() += 1;
            }
            case.slot += rng.gen_range(0..3);
        }
    }
    ledger.print("accounting");
    for op in NEUTRAL_OPS {
        assert!(ran.get(&format!("{op:?}")).copied().unwrap_or(0) > 0, "{op:?} never ran");
    }
}

#[test]
fn share_moves_keep_the_price() {
    let mut ledger = Ledger::default();
    let mut ran = std::collections::BTreeMap::<String, usize>::new();
    let mut rng = StdRng::seed_from_u64(seed() ^ 2);
    for mut case in random_cases(2) {
        for op in SHARE_OPS {
            if run(op, &mut case, &mut ledger, &mut rng) {
                *ran.entry(format!("{op:?}")).or_default() += 1;
            }
            case.slot += rng.gen_range(0..3);
        }
    }
    ledger.print("share moves");
    for op in SHARE_OPS {
        assert!(ran.get(&format!("{op:?}")).copied().unwrap_or(0) > 0, "{op:?} never ran");
    }
}

#[test]
fn losses_keep_the_price_and_never_add_depth() {
    let mut ledger = Ledger::default();
    let mut ran = std::collections::BTreeMap::<String, usize>::new();
    let mut rng = StdRng::seed_from_u64(seed() ^ 3);
    for mut case in random_cases(3) {
        for op in LOSS_OPS {
            if run(op, &mut case, &mut ledger, &mut rng) {
                *ran.entry(format!("{op:?}")).or_default() += 1;
            }
            case.slot += rng.gen_range(0..3);
        }
    }
    ledger.print("losses");
    for op in LOSS_OPS {
        let name = format!("{op:?}");
        assert!(ledger.probes.get(&name).is_some_and(|row| row[0] > 0), "{name} had no paired quotes");
    }
    for op in LOSS_OPS {
        assert!(ran.get(&format!("{op:?}")).copied().unwrap_or(0) > 0, "{op:?} never ran");
    }
}

/// The state a quote failure is read against.
fn detail(m: &Market) -> String {
    let v = view(m);
    format!(
        "point {:?} inventory {:?} spot {:?} offsets ({}, {}) cash ({}, {}) supply {} hlp srlp ({}, {}) hlp debt ({}, {}) frozen {} anchor {} exempt ({}, {}) tail {} recognized {} vol {} ema {}",
        v.point,
        v.inventory,
        v.spot,
        m.amm.hlp_funding_base_pricing_offset_nad,
        m.amm.hlp_funding_quote_pricing_offset_nad,
        m.base_side.reserves.cash_reserve,
        m.quote_side.reserves.cash_reserve,
        v.supply,
        m.base_hlp_vault.srlp_shares,
        m.quote_hlp_vault.srlp_shares,
        m.base_hlp_vault.debt_shares,
        m.quote_hlp_vault.debt_shares,
        m.amm.frozen_hlp_mask,
        m.amm.bucket_price_anchor,
        m.base_hlp_vault.write_off_recovery_exempt,
        m.quote_hlp_vault.write_off_recovery_exempt,
        m.amm.concentrated_curve_cache.tail_liquidity,
        m.oracle.recognized_tail_liquidity,
        m.amm.volatility_accumulator_nad,
        m.amm.price_ema_e18,
    )
}

/// On a CPMM-native guided market the unclamped guided invariant is
/// `y^λ + (O·x)^λ = C` (`dy/dx = -O^λ (y/x)^(1-λ)`, the bounded rule
/// `P = N exp(λ ln(O/N))` inside the clamp). A write-off shrinks the native
/// point down its ray: the exact output of every trade falls, and the
/// certified quote, which may rise by its certification slack, stays at or
/// below the exact output before the loss: no depth is added.
#[test]
fn guided_losses_never_raise_the_exact_output() {
    for lambda in [9_000_u16, 9_990, 9_999] {
        let mut m = test_market(10_000_000_000, 10_000_000_000);
        m.base_side.asset_decimals = 6;
        m.quote_side.asset_decimals = 6;
        m.config.swap_fee_bps = 30;
        guide(&mut m, lambda);
        let debt = m.side(MarketAsset::Quote).reserves.cash_reserve / 10;
        let mut position = seed_position(&mut m, MarketAsset::Quote, debt, debt * 95 / 100);
        next_slot_principal(&mut m);
        m.refresh_risk_at_slot(1).unwrap();
        touch(&mut m, 1);
        let mut t = m.clone();
        emergency_at(&mut t, &mut position, MarketAsset::Quote, 1).unwrap();
        let l = f64::from(lambda) / 10_000.0;
        let exact = |mk: &Market, dx_atoms: u64| -> f64 {
            let p = view(mk).point;
            let (x, y) = (p.base_reserve as f64, p.quote_reserve as f64);
            let o = mk.oracle.runtime.observation().unwrap().price_e18 as f64 / PRICE_SCALE as f64;
            let dx = dx_atoms as f64 * atom_nad(mk, MarketAsset::Base) as f64;
            let c = y.powf(l) + (o * x).powf(l);
            let y_end = (c - (o * (x + dx)).powf(l)).powf(1.0 / l);
            (y - y_end) / atom_nad(mk, MarketAsset::Quote) as f64
        };
        for amount in [100_000_u64, 1_000_000, 10_000_000, 100_000_000, 1_000_000_000] {
            let probe = Probe { asset_in: MarketAsset::Base, amount };
            let (qb, qa) = (quote(&m, 1, probe).unwrap(), quote(&t, 1, probe).unwrap());
            // The base fee comes off the input first (30 bps, rounded up).
            let dx = amount - (amount * 30).div_ceil(10_000);
            let (eb, ea) = (exact(&m, dx), exact(&t, dx));
            let label = format!("lambda {lambda} in {amount}: certified {} -> {} exact {eb:.2} -> {ea:.2}", qb.out, qa.out);
            assert!(ea <= eb, "{label}: the exact output grew");
            assert!(qb.out as f64 <= eb && qa.out as f64 <= ea, "{label}: a certified quote above its exact output");
            assert!(qa.out as f64 <= eb, "{label}: the quote after the loss beats the exact output before it");
            let tol = certificate_tolerance(&m, &view(&m), probe) as f64;
            assert!(eb - qb.out as f64 <= tol && ea - qa.out as f64 <= tol, "{label}: slack beyond the certificate allowance {tol}");
        }
    }
}

/// No quote grows. On an oracle-guided curve the executable quote is a
/// certified lower bound of the guided invariant's exact output:
/// `BoundedOracleCurve::solve_output` accepts the first output whose
/// invariant excess is certified nonnegative once its Newton correction is
/// within `refinement_radius` quanta, the larger of the certificate's
/// interval width times `y + P·x` (plus two quanta) and a 1e-10 share of the
/// output inventory. A shallower curve can certify closer to its exact
/// output, so after a loss the quote can rise by at most that slack while the
/// exact output falls (`guided_losses_never_raise_the_exact_output`). The
/// width is bounded by the integration error `ERROR_Q56` (1e-9 relative),
/// so the allowance is `(y + P·x) / 10^9` in output atoms plus three (the
/// two quanta and the output floor). Native curves get none.
fn certificate_tolerance(m: &Market, v: &View, probe: Probe) -> u64 {
    if m.oracle.policy.lambda_bps == 0 {
        return 0;
    }
    let spot = v.spot.unwrap();
    let (input_nad, output_nad, price, out_asset) = match probe.asset_in {
        MarketAsset::Base => (v.point.base_reserve, v.point.quote_reserve, spot.base_e18, MarketAsset::Quote),
        MarketAsset::Quote => (v.point.quote_reserve, v.point.base_reserve, spot.quote_e18, MarketAsset::Base),
    };
    let scale = output_nad as f64 + input_nad as f64 * price as f64 / PRICE_SCALE as f64;
    (scale / 1e9 / atom_nad(m, out_asset) as f64).ceil() as u64 + 3
}

#[allow(clippy::too_many_arguments)]
fn assert_no_quote_growth(
    op: Option<Op>,
    label: &str,
    before_m: &Market,
    after_m: &Market,
    before: &View,
    probes: &[Probe],
    qb: &[Option<Q>],
    qa: &[Option<Q>],
    slack: Allowance,
) {
    for ((probe, b), a) in probes.iter().zip(qb).zip(qa) {
        let (Some(b), Some(a)) = (b, a) else { continue };
        let (b, a) = same_net(before_m, after_m, *probe, *b, *a);
        let tol = certificate_tolerance(before_m, before, *probe)
            + quote_tolerance(before_m, before, *probe, if slack.base_nad <= 1 && slack.quote_nad <= 1 { Allowance::EXACT } else { slack })
            + rounding_tolerance(before_m, before, *probe, b.rounding.abs_diff(a.rounding));
        let mut accepted = a.out <= b.out + tol;
        if !accepted && op == Some(Op::ExternalFlash) && verify_charges() && fee_floor(before_m,after_m,*probe,b,a) {
            assert!(!fee_floor(before_m,after_m,*probe,b,Q { out: a.out ^ 1, ..a }));
            assert!(!fee_floor(before_m,after_m,*probe,b,Q { bonus: 1, ..a }));
            assert!(!fee_floor(before_m,after_m,*probe,b,Q { divergence: a.divergence ^ 1, ..a }));
            eprintln!("VERIFIED fee floors, 3 controls passed: {label} {probe:?} {b:?} -> {a:?}");
            accepted = true;
        }
        assert!(
            accepted,
            "{label}: {probe:?} quoted {} -> {} (no growth, allowance {tol}) {b:?} -> {a:?}\n before {}\n after  {}",
            b.out,
            a.out,
            detail(before_m),
            detail(after_m)
        );
    }
}

// ---------------------------------------------------------------------------
// Authorized movers: each ends at its modeled endpoint.
// ---------------------------------------------------------------------------

/// A spot swap at `slot` with the depth refill on or off. Returns the settled
/// market and the quote it settled.
fn settle_swap(m: &Market, slot: u64, asset_in: MarketAsset, amount: u64, refill: bool) -> Option<(Market, AmmSwapQuote)> {
    settle_book(m, slot, asset_in, amount, refill, true)
}

// Leverage and liquidation use the ordinary book. Compare their sale
// endpoint against the same book, without customer inventory or aging.
fn settle_book(
    m: &Market,
    slot: u64,
    asset_in: MarketAsset,
    amount: u64,
    refill: bool,
    routed: bool,
) -> Option<(Market, AmmSwapQuote)> {
    let mut t = m.clone();
    // A fresh invocation's runtime, as in `quote`.
    if t.oracle.policy.lambda_bps > 0 {
        let observation = t.oracle.runtime.observation().ok()?;
        t.oracle.runtime = RuntimePricing::bind(t.oracle.policy, observation);
    }
    let request = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    };
    let mut prepared = if routed {
        request.prepare(&mut t)
    } else {
        request.prepare_ordinary_reference(&mut t)
    }
    .ok()?;
    prepared.funds_depth_refill &= refill;
    let quote = prepared.quote;
    prepared
        .finalize_state(&mut t, slot, 0, ProtocolAuctionSplit::default())
        .ok()?;
    Some((t, quote))
}

/// Relative distance in parts per 10^18.
fn rel_e18(a: u128, b: u128) -> u128 {
    if a == b {
        return 0;
    }
    crate::math::mul_div_u128(a.abs_diff(b), PRICE_SCALE, a.max(b)).unwrap_or(u128::MAX)
}

/// A swap's settled spot is its quote's reserve end price. The swap stores
/// the curve cache its quote built at the endpoint, so the spot read back is
/// that price exactly; when a paid hLP funding or the vault rebuild makes it
/// refit the curve at the same point instead, the read is the refit's spot
/// at that point. The two are fits of one point, center and shape whose
/// spot reads differ by the solver's rounding: `REFIT_E18` (1e-8) is the
/// largest such gap measured, on a 4x curve in `losses_keep_price` (8e-9);
/// this is a measured bound, not a derived one. With the refill off the unpriced
/// remainder only changes by paid funding scaling the point down (never up).
/// With it on, the settled state differs from the refill-off one only by the
/// funded step: inventory equal, the fee asset's remainder smaller by
/// `min(remainder, base fee / 2, kept LP fee)` (one atom), the other axis and
/// the curve's center and shape untouched.
const REFIT_E18: u128 = 10_000_000_000; // 1e-8

#[test]
fn swaps_end_at_their_quoted_endpoint_and_refill_only_by_their_fee() {
    let mut ledger = Ledger::default();
    let mut rng = StdRng::seed_from_u64(seed() ^ 4);
    let (mut swaps, mut steps) = (0, 0);
    for mut case in random_cases(4) {
        for _ in 0..4 {
            case.slot += 1;
            touch(&mut case.m, case.slot);
            let asset_in = if rng.gen_bool(0.5) { MarketAsset::Base } else { MarketAsset::Quote };
            let coordinate = match asset_in {
                MarketAsset::Base => view(&case.m).point.base_reserve,
                MarketAsset::Quote => view(&case.m).point.quote_reserve,
            } / atom_nad(&case.m, asset_in);
            let amount = u64::try_from(coordinate / [1_000_u128, 100, 20, 5][rng.gen_range(0..4)]).unwrap_or(0).max(1);
            let label = format!("{} slot {} swap {asset_in:?} {amount}", case.label, case.slot);
            let Some(checked) = check_swap(&label, &mut ledger, &case.m, case.slot, asset_in, amount) else { continue };
            swaps += 1;
            steps += usize::from(checked.stepped);
            case.m = if rng.gen_bool(0.5) { checked.off } else { checked.on.unwrap_or(checked.off) };
        }
    }
    ledger.print("swaps");
    println!("swaps {swaps}, refill steps {steps}");
    assert!(swaps > cases() && steps > 0, "swaps {swaps} steps {steps}");
}

/// A swap settled with its refill step off and on.
struct CheckedSwap {
    off: Market,
    on: Option<Market>,
    stepped: bool,
}

/// The swap's frame. With the refill off its settled spot is its quoted end
/// price; the stored curve is either the quote's own cache at the endpoint
/// or, when the rebuild pays funding or writes off, the refit there, whose
/// spot read differs by at most `REFIT_E18`. With the refill on, the state
/// differs from the refill-off one by the funded step alone: inventory
/// equal, the fee asset's remainder smaller by
/// `min(remainder, base fee / 2, kept LP fee)` (one atom; a step the curve
/// cannot fit is skipped), the other axis untouched. The remainder a step
/// takes can be one the same swap's hLP funding payment just left.
fn check_swap(label: &str, ledger: &mut Ledger, m: &Market, slot: u64, asset_in: MarketAsset, amount: u64) -> Option<CheckedSwap> {
    let before = view(m);
    let (off, sq) = settle_swap(m, slot, asset_in, amount, false)?;
    off.assert_market_invariants().unwrap();
    let after = view(&off);
    assert_curve_function_kept(label, &before, &after);
    let spot = after.spot.unwrap();
    let gap = rel_e18(spot.base_e18, sq.reserve_end_price_e18);
    ledger.record("swap endpoint (rel e18)", 0, 0, gap);
    // With an unpriced remainder the floored output's fraction of an atom
    // stays unpriced (below), so the priced point can sit up to one output
    // atom from the curve's exact endpoint: that atom over the output
    // coordinate, on top of the refit read.
    let out_coordinate = match asset_in.opposite() {
        MarketAsset::Base => after.point.base_reserve,
        MarketAsset::Quote => after.point.quote_reserve,
    };
    let atom_gap = crate::math::mul_div_ceil_u128(atom_nad(m, asset_in.opposite()), PRICE_SCALE, out_coordinate.max(1)).unwrap();
    assert!(gap <= REFIT_E18 + atom_gap, "{label}: spot {} vs quoted end {} (allowance {})", spot.base_e18, sq.reserve_end_price_e18, REFIT_E18 + atom_gap);
    let offsets = |m: &Market| (m.amm.hlp_funding_base_pricing_offset_nad, m.amm.hlp_funding_quote_pricing_offset_nad);
    // Without hLP vaults the curve's endpoint is exact in nad and the
    // reserves move in atoms: with a remainder, the output's floored
    // fraction stays unpriced (at most one output atom), and on the input
    // axis the endpoint pays exactly the floored output, so the input it used
    // is short of the credited input by at most what one more output atom
    // costs at the end price. Only more unpriced, never less. With hLP vaults
    // the rebuild re-hedges at the end price, which moves inventory (priced
    // or not) between the vaults and the ordinary LPs, and paid funding is
    // kept out of the point: the offsets follow the inventory, not the price,
    // and only the endpoint above is asserted.
    let (ob, oa) = (offsets(m), offsets(&off));
    let out_asset = asset_in.opposite();
    if !m.has_active_hlp() {
        let out_atom = atom_nad(m, out_asset);
        let end = sq.reserve_end_price_e18;
        // Plus the endpoint's own sub-atom rounding in nad (its closed form
        // rounds each segment's coordinates; a few nad, 16 allowed).
        let input_bound = match out_asset {
            MarketAsset::Quote => crate::math::mul_div_ceil_u128(out_atom, PRICE_SCALE, end).unwrap(),
            MarketAsset::Base => crate::math::mul_div_ceil_u128(out_atom, end, PRICE_SCALE).unwrap(),
        } + 16;
        for (asset, (b, a)) in [(MarketAsset::Base, (ob.0, oa.0)), (MarketAsset::Quote, (ob.1, oa.1))] {
            assert!(a <= b, "{label}: a refill-off swap priced {asset:?} remainder {b} -> {a}");
            let bound = if asset == out_asset { out_atom } else { input_bound } as i128;
            assert!(b - a <= bound, "{label}: the {asset:?} remainder grew by {} (bound {bound})", b - a);
        }
    }
    let Some((on, quote_on)) = settle_swap(m, slot, asset_in, amount, true) else {
        return Some(CheckedSwap { off, on: None, stepped: false });
    };
    assert_eq!(quote_on.amount_out, sq.amount_out, "{label}: the step changed the trade");
    assert_eq!(view(&on).inventory, after.inventory, "{label}: the step changed inventory");
    let (on_o, off_o) = (offsets(&on), offsets(&off));
    let fee_asset = asset_in;
    let (moved, other) = match fee_asset {
        MarketAsset::Base => (on_o.0 - off_o.0, on_o.1 - off_o.1),
        MarketAsset::Quote => (on_o.1 - off_o.1, on_o.0 - off_o.0),
    };
    assert_eq!(other, 0, "{label}: the step moved the other axis");
    let remainder = match fee_asset {
        MarketAsset::Base => off_o.0,
        MarketAsset::Quote => off_o.1,
    }
    .unsigned_abs();
    let base_fee = crate::transitions::amm::base_fee_amount_ceil(sq.fee.reserve_credit, m.config.swap_fee_bps)
        .unwrap()
        .min(sq.fee.base_fee_debit);
    let kept = m.kept_lp_fee(base_fee, 0).unwrap();
    let atom = atom_nad(m, fee_asset);
    let funded = (u128::from(base_fee) * atom / 2).min(u128::from(kept) * atom);
    let expected = remainder.min(funded);
    assert!(moved >= 0, "{label}: the step went the wrong way {moved}");
    assert!(
        moved == 0 || (moved as u128).abs_diff(expected) <= atom,
        "{label}: step {moved} vs funded {expected} (remainder {remainder}, base fee {base_fee}, kept {kept})"
    );
    assert_curve_function_kept(label, &after, &view(&on));
    on.assert_market_invariants().unwrap();
    Some(CheckedSwap { off, on: Some(on), stepped: moved > 0 })
}

// ---------------------------------------------------------------------------
// hLP distress: the freeze, the terminal close and the flash rescue keep the
// point at entry (README, "Losses never move the price").
// ---------------------------------------------------------------------------

/// `m` with the borrowed asset's index of `target`'s vault lifted by
/// `lift_bps`: public interest accrues into the live reserve and both
/// interest sources are recognized, as an accrual would leave them.
fn lift_funding(m: &mut Market, target: MarketAsset, lift_bps: u128) -> Option<()> {
    let borrowed = target.opposite();
    let before = m.public_unpaid_interest(borrowed).ok()?;
    let index = match borrowed {
        MarketAsset::Base => &mut m.debt.base_borrow_index_nad,
        MarketAsset::Quote => &mut m.debt.quote_borrow_index_nad,
    };
    *index = *index * (10_000 + lift_bps) / 10_000;
    let accrued = m.public_unpaid_interest(borrowed).ok()? - before;
    m.side_mut(borrowed).reserves.live_reserve += accrued;
    m.recognize_accrued_interest(borrowed).ok()?;
    m.assert_interest_ledgers().ok()
}

fn vault(m: &Market, target: MarketAsset) -> HlpVault {
    match target {
        MarketAsset::Base => m.base_hlp_vault,
        MarketAsset::Quote => m.quote_hlp_vault,
    }
}

/// Check the kept-point frame of a transition `f` applied to `m` at `slot`.
/// Returns whether it ran.
fn keeps_point(label: &str, family: &str, ledger: &mut Ledger, m: &Market, slot: u64, f: impl FnOnce(&mut Market) -> Option<()>) -> Option<Market> {
    let probes = probes(m);
    let qk = quotes(m, slot, &probes);
    let mut t = m.clone();
    f(&mut t)?;
    t.assert_market_invariants().unwrap_or_else(|e| panic!("{label}: invariants {e:?}"));
    let qa = quotes(&t, slot, &probes);
    assert_loss(None, label, ledger, family, m, &t, &view(m), &view(&t), &probes, &qk, &qa);
    Some(t)
}

#[test]
fn hlp_freeze_close_and_rescue_keep_the_point_at_entry() {
    let mut ledger = Ledger::default();
    let mut rng = StdRng::seed_from_u64(seed() ^ 5);
    let mut ran = std::collections::BTreeMap::<&str, usize>::new();
    let mut seen = 0;
    while seen < cases() {
        let Some(case) = random_case(&mut rng, seen + 10_000) else { continue };
        if !case.m.has_active_hlp() {
            continue;
        }
        seen += 1;
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let v = vault(&case.m, target);
            if v.srlp_shares == 0 || v.debt_shares == 0 {
                continue;
            }
            let slot = case.slot + 1;
            // A small funding gap: the partial rescue.
            let mut m = case.m.clone();
            touch(&mut m, slot);
            if lift_funding(&mut m, target, rng.gen_range(5..200)).is_some() {
                m.update_at_slot(slot).ok();
                if let Ok((quote, resumed)) = m.price_hlp_flash_recovery(target, fee(), fee()) {
                    let label = format!("{} {target:?} rescue (full {})", case.label, quote.full);
                    let family = if quote.full { "rescue (full)" } else { "rescue (partial)" };
                    if keeps_point(&label, family, &mut ledger, &m, slot, |t| {
                        t.begin_hlp_flash_recovery(quote).ok()?;
                        if quote.full {
                            t.settle_terminal_hlp_flash(quote, u64::MAX, slot).ok().map(|_| ())
                        } else {
                            t.settle_hlp_flash_recovery(quote, resumed, slot).ok().map(|_| ())
                        }
                    })
                    .is_some()
                    {
                        *ran.entry(family).or_default() += 1;
                    }
                }
            }
            // A vault worth less than its debt: freeze, then the terminal
            // close (`close_insolvent_hlp`) or the full flash close.
            let mut m = case.m.clone();
            touch(&mut m, slot);
            if lift_funding(&mut m, target, rng.gen_range(5_000..30_000)).is_none() {
                continue;
            }
            let label = format!("{} {target:?} freeze", case.label);
            let Some(frozen) = keeps_point(&label, "freeze", &mut ledger, &m, slot, |t| {
                t.prepare_amm_for_swap(slot).ok()?;
                t.freeze_negative_hlp_vaults().ok()?;
                t.hlp_frozen(target).then_some(())
            }) else {
                continue;
            };
            *ran.entry("freeze").or_default() += 1;
            let label = format!("{} {target:?} close_insolvent_hlp", case.label);
            if keeps_point(&label, "terminal close", &mut ledger, &frozen, slot, |t| {
                let start = t.operation_start_mark_e18().ok()?;
                let plan = t.prepare_terminal_hlp_waterfall(target, slot, 0, 0).ok()?;
                plan.consume(t, u64::MAX).ok()?;
                let point = t.pricing_point_before_loss().ok()?;
                t.book_protocol_interest(ProtocolAuctionSplit::default()).ok()?;
                t.finalize_amm_socialized_loss_and_observe_risk(slot, point).ok()?;
                t.cap_risk_at_operation_start(start).ok()
            })
            .is_some()
            {
                *ran.entry("terminal close").or_default() += 1;
            }
            if let Ok((quote, _)) = frozen.price_hlp_flash_recovery(target, fee(), fee()) {
                if quote.full {
                    let label = format!("{} {target:?} full flash close", case.label);
                    if keeps_point(&label, "flash close (full)", &mut ledger, &frozen, slot, |t| {
                        t.begin_hlp_flash_recovery(quote).ok()?;
                        t.settle_terminal_hlp_flash(quote, u64::MAX, slot).ok().map(|_| ())
                    })
                    .is_some()
                    {
                        *ran.entry("flash close (full)").or_default() += 1;
                    }
                }
            }
        }
    }
    ledger.print("hLP distress");
    println!("{ran:?}");
    for family in ["freeze", "terminal close"] {
        assert!(ran.get(family).copied().unwrap_or(0) > 0, "{family} never ran: {ran:?}");
    }
}

// ---------------------------------------------------------------------------
// Liquidations sold through the curve and leverage trades: the trade moves
// the price exactly as the same spot sale; the write-off after it does not.
// ---------------------------------------------------------------------------

/// Compare against the priced point prepared before the write-off. The vault
/// rebuild after the clipping step can reduce depth again, so the point
/// computed from final inventory is an upper bound, not an equality target.
/// Check the ray and both depth coordinates separately. Use unbounded products.
fn assert_clipped_sale(endpoint: ConcentratedCurvePoint, after: &Market) {
    if after.curve_wiped() {
        return;
    }
    let v = view(after);
    let (x, y) = (endpoint.base_reserve, endpoint.quote_reserve);
    let (b, q) = (v.inventory.base_reserve, v.inventory.quote_reserve);
    let floor = |a: u128, n: u128, d: u128| -> u128 {
        (num_bigint::BigUint::from(a) * n / d).try_into().unwrap()
    };
    let (cap_x, cap_y) = if x <= b && y <= q {
        (x, y)
    } else if floor(y, b, x) <= q {
        (b, floor(y, b, x))
    } else {
        (floor(x, q, y), q)
    };
    let a = after.ordinary_curve_point_nad().unwrap();
    assert!(a.base_reserve <= x && a.quote_reserve <= y, "depth grew from {endpoint:?} to {a:?}");
    assert!(a.base_reserve <= b && a.quote_reserve <= q);
    // At most one normalized unit is lost when projecting to the other axis.
    assert!(a.base_reserve <= cap_x + 1 && a.quote_reserve <= cap_y + 1, "cap {cap_x} {cap_y}, got {a:?}");
    let slack = point_slack(after, &v);
    assert!(on_ray(&endpoint, &a, slack), "sale left its ray: {endpoint:?} -> {a:?}");
}

fn curve_sold_at(m: &mut Market, position: &LeveragePosition, debt_asset: MarketAsset, slot: u64) -> Result<(u128, u64, u64)> {
    fresh_runtime(m);
    let q = m.quote_flash_liquidation(&LiquidationPositionRef::Leverage(position), debt_asset, 0, true, fee(), fee(), fee())?;
    let terms = m.flash_amm_settlement_terms(&LiquidationPositionRef::Leverage(position), debt_asset, q, fee())?;
    let mut swap = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in: debt_asset.opposite(),
        reserve_credit: q.collateral_credit,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(m, SwapCashPolicy::LiquidationQuote)?;
    if swap.quote.amount_out < terms.obligation {
        return Err(ErrorCode::InsufficientOutputAmount.into());
    }
    let trade_end = swap.quote.reserve_end_price_e18;
    let policy = SwapCashPolicy::SettleLiquidation {
        debt_asset,
        isolated: true,
        full: q.full,
        shares: terms.allocation.shares,
        principal_removed: terms.allocation.principal,
        debt_reduced: terms.allocation.debt,
        repayment: terms.repayment,
        junior_loss_cap: None,
    };
    let endpoint = swap.concentrated_transition.as_ref().unwrap().final_ordinary_point_nad(m)?;
    swap.bind_liquidation(m, policy)?;
    let fee_credit = LeverageSwapFeeCredit::from_total_actual_credit(&swap.leverage_quote(), swap.quote.fee.claimable_fee_debit)?;
    let state = swap.apply(m, policy, fee_credit, slot, 0, ProtocolAuctionSplit::default(), None)?;
    if q.full {
        assert_clipped_sale(endpoint, m);
    }
    Ok((trade_end, state.lifecycle.socialized_principal_loss, q.collateral_credit))
}

/// The trade's own endpoint: `after` matches the plain sale `plain` of the
/// same input from the same state in price (the refit reads at most
/// `REFIT_E18` apart), and holds at most its priced point, on its ray (the
/// write-off after the sale only shrinks it).
fn assert_sale_endpoint(label: &str, ledger: &mut Ledger, family: &str, after: &Market, plain: &Market, trade_end: Option<u128>) {
    let (va, vp) = (view(after), view(plain));
    if va.wiped {
        return;
    }
    let gap = rel_e18(va.spot.unwrap().base_e18, vp.spot.unwrap().base_e18);
    ledger.record(family, 0, 0, gap);
    assert!(gap <= REFIT_E18, "{label}: spot {} vs the plain sale's {}", va.spot.unwrap().base_e18, vp.spot.unwrap().base_e18);
    if let Some(end) = trade_end {
        let gap = rel_e18(va.spot.unwrap().base_e18, end);
        assert!(gap <= REFIT_E18, "{label}: spot {} vs the quoted end {end}", va.spot.unwrap().base_e18);
    }
    // With hLP vaults the trade's plan rebuilds the vaults under its own cash
    // policy (a close repays debt into cash first), so the ordinary inventory
    // can differ from the plain sale's by a re-hedge at the same price; only
    // the price is compared here. Full closes also run assert_clipped_sale.
    if after.has_active_hlp() || plain.has_active_hlp() {
        assert_curve_function_kept(label, &vp, &va);
        return;
    }
    let (a, p) = (va.point, vp.point);
    let slack = |asset| atom_nad(after, asset) + 8;
    assert!(
        a.base_reserve <= p.base_reserve + slack(MarketAsset::Base) && a.quote_reserve <= p.quote_reserve + slack(MarketAsset::Quote),
        "{label}: point {a:?} beyond the plain sale's {p:?}"
    );
    assert_curve_function_kept(label, &vp, &va);
}

fn prepare_lev(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64, policy: SwapCashPolicy) -> Option<PreparedLeverageSwap> {
    fresh_runtime(m);
    let mut prepared = SwapRequest { current_slot: slot, current_unix_timestamp: 0, asset_in, reserve_credit: amount, protocol_fee_bps: 0 }
        .prepare_with_cash_policy(m, policy)
        .ok()?;
    prepared.funds_depth_refill = false;
    Some(prepared)
}

#[test]
fn curve_sold_liquidations_and_leverage_trades_end_at_the_sale_endpoint() {
    let mut ledger = Ledger::default();
    let mut rng = StdRng::seed_from_u64(seed() ^ 6);
    let mut ran = std::collections::BTreeMap::<&str, usize>::new();
    for case in random_cases(6) {
        let slot = case.slot + 1;
        let mut base = case.m.clone();
        touch(&mut base, slot);
        let pick = |rng: &mut StdRng| if rng.gen_bool(0.5) { MarketAsset::Base } else { MarketAsset::Quote };
        // A flash full close sold through the curve, with a shortfall.
        {
            let debt_asset = pick(&mut rng);
            let mut m = base.clone();
            let debt = m.side(debt_asset).reserves.cash_reserve / 1_000 * rng.gen_range(5..40);
            let collateral = (other_side_atoms(&m, debt_asset, debt) as f64 * 0.97) as u64;
            if debt > 0 && collateral > 0 {
                let Some(position) = try_seed_position(&mut m, debt_asset, debt, collateral) else { continue };
                next_slot_principal(&mut m);
                if m.refresh_risk_at_slot(slot).is_ok() {
                    let mut t = m.clone();
                    if let Ok((end, loss, sold)) = curve_sold_at(&mut t, &position, debt_asset, slot) {
                        t.assert_market_invariants().unwrap();
                        if let Some((plain, _)) = settle_book(&m, slot, debt_asset.opposite(), sold, false, false) {
                            let label = format!("{} curve-sold close {debt_asset:?}", case.label);
                            assert_sale_endpoint(&label, &mut ledger, "curve-sold close", &t, &plain, Some(end));
                            if loss > 0 && m.has_active_hlp() && !t.curve_wiped() {
                                *ran.entry("active hLP write-off").or_default() += 1;
                            }
                            *ran.entry("curve-sold close").or_default() += 1;
                        }
                    }
                }
            }
        }
        // A leverage open: a borrow (accounting) and a spot sale of the
        // notional.
        {
            let debt_asset = pick(&mut rng);
            let mut t = base.clone();
            let margin = (t.side(debt_asset).reserves.cash_reserve / 1_000 * rng.gen_range(1..20)).max(1);
            if let Some(prepared) = prepare_lev(&mut t, debt_asset, 2 * margin, slot, SwapCashPolicy::Borrow { asset: debt_asset, amount: margin }) {
                let quote = prepared.leverage_quote();
                let mut position = empty_position();
                let opened = t
                    .open_leverage(
                        &mut position,
                        Pubkey::new_unique(),
                        Pubkey::new_unique(),
                        Pubkey::new_unique(),
                        Pubkey::new_unique(),
                        Pubkey::default(),
                        0,
                        debt_asset,
                        margin,
                        20_000,
                        quote.amount_out,
                        prepared,
                        full_fee_credit(&quote),
                        0,
                        slot,
                        255,
                        0,
                        ProtocolAuctionSplit::default(),
                        LeverageCollateralFee::default(),
                    )
                    .is_ok();
                if opened {
                    t.assert_market_invariants().unwrap();
                    if let Some((plain, _)) = settle_book(&base, slot, debt_asset, 2 * margin, false, false) {
                        let label = format!("{} leverage open {debt_asset:?}", case.label);
                        assert_sale_endpoint(&label, &mut ledger, "leverage open", &t, &plain, Some(quote.reserve_end_price_e18));
                        *ran.entry("leverage open").or_default() += 1;
                    }
                }
            }
        }
        // Partial and full closes of a healthy position: a spot sale of the
        // collateral slice and a repayment (accounting).
        for close_bps in [5_000_u16, 10_000] {
            let debt_asset = pick(&mut rng);
            let mut m = base.clone();
            let debt = m.side(debt_asset).reserves.cash_reserve / 1_000 * rng.gen_range(5..50);
            let collateral = other_side_atoms(&m, debt_asset, debt).saturating_mul(2);
            if debt == 0 || collateral == 0 {
                continue;
            }
            let Some(mut position) = try_seed_position(&mut m, debt_asset, debt, collateral) else { continue };
            next_slot_principal(&mut m);
            if m.refresh_risk_at_slot(slot).is_err() {
                continue;
            }
            let Ok(slice) = m.leverage_close_slice(&position, close_bps) else { continue };
            let mut t = m.clone();
            let policy = SwapCashPolicy::Close {
                debt_asset,
                debt_shares: position.debt_shares,
                debt_principal: position.debt_principal,
                shares_to_burn: slice.debt_shares,
                full: slice.collateral_amount == position.collateral_amount,
            };
            let Some(prepared) = prepare_lev(&mut t, debt_asset.opposite(), slice.collateral_amount, slot, policy) else { continue };
            let quote = prepared.leverage_quote();
            let closed = if close_bps == 10_000 {
                t.close_leverage(&mut position, 0, prepared, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), slot, LeverageCollateralFee::default()).is_ok()
            } else {
                t.partial_close_leverage(&mut position, close_bps, 0, prepared, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), slot, 0, LeverageCollateralFee::default())
                    .is_ok()
            };
            if !closed {
                continue;
            }
            t.assert_market_invariants().unwrap();
            if let Some((plain, _)) = settle_book(&m, slot, debt_asset.opposite(), slice.collateral_amount, false, false) {
                let family = if close_bps == 10_000 { "leverage close (full)" } else { "leverage close (partial)" };
                let label = format!("{} {family} {debt_asset:?}", case.label);
                assert_sale_endpoint(&label, &mut ledger, family, &t, &plain, Some(quote.reserve_end_price_e18));
                *ran.entry(family).or_default() += 1;
            }
        }
    }
    ledger.print("sales (rel e18)");
    println!("{ran:?}");
    for family in ["active hLP write-off", "curve-sold close", "leverage open", "leverage close (partial)", "leverage close (full)"] {
        assert!(ran.get(family).copied().unwrap_or(0) > 0, "{family} never ran: {ran:?}");
    }
}

// ---------------------------------------------------------------------------
// Recenter, ramp and oracle report: the curve function changes as modeled at
// unchanged priced inventory.
// ---------------------------------------------------------------------------

/// The controller's documented step (`advance_one_concentrated_controller_target`):
/// toward the EMA, clamped between the center and executable spot, by
/// `max(adjustment step, distance / 5)` of the distance.
fn modeled_center(m: &Market) -> Option<u128> {
    let center = m.amm.center_price_e18;
    let ema = m.amm.price_ema_e18;
    let spot = m.current_concentrated_spot_price_e18().ok()??;
    let step_nad = u128::from(m.config.amm.adjustment_step_nad);
    let target = if crate::math::mul_div_u128(center.abs_diff(ema), u128::from(NAD), center).ok()? <= step_nad {
        ema
    } else {
        ema.clamp(center.min(spot), center.max(spot))
    };
    let distance = crate::math::mul_div_u128(center.abs_diff(target), u128::from(NAD), center).ok()?;
    let step = step_nad.max(distance / 5);
    if distance <= step {
        return None;
    }
    Some(if target >= center {
        center + crate::math::mul_div_u128(target - center, step, distance).ok()?
    } else {
        center - crate::math::mul_div_ceil_u128(center - target, step, distance).ok()?
    })
}

#[test]
fn recenters_move_only_the_center_as_the_controller_models() {
    let mut rng = StdRng::seed_from_u64(seed() ^ 7);
    let (mut moved, mut tried) = (0, 0);
    let mut seen = 0;
    while seen < cases() {
        let Some(case) = random_case(&mut rng, seen + 20_000) else { continue };
        if case.m.config.amm.adjustment_step_nad == 0 || case.m.amm.frozen_hlp_mask != 0 {
            continue;
        }
        seen += 1;
        let slot = case.slot + 1;
        let mut m = case.m.clone();
        touch(&mut m, slot);
        // Lift spot above the center, as after a rise, then let the EMA
        // run past it with the move funded by protected profit.
        let lift = view(&m).point.quote_reserve / atom_nad(&m, MarketAsset::Quote) / 20;
        let Some((lifted, _)) = settle_swap(&m, slot, MarketAsset::Quote, u64::try_from(lift).unwrap_or(0).max(1), false) else { continue };
        let mut m = lifted;
        let slot = slot + 1;
        if m.prepare_amm_for_swap(slot).is_err() {
            continue;
        }
        let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        m.amm.price_ema_e18 = spot + spot / [2_u128, 10, 100][rng.gen_range(0..3)];
        m.amm.protected_floor_per_share_nad = 0;
        m.amm.deferred_controller_target.clear();
        let before = view(&m);
        let bucket = (m.base_side.reserves.protected_recenter_reserve, m.quote_side.reserves.protected_recenter_reserve);
        let Some(candidate) = modeled_center(&m) else { continue };
        let label = format!("{} recenter {} -> {candidate}", case.label, before.center);
        tried += 1;
        let mut t = m.clone();
        let Ok(committed) = t.advance_one_amm_controller_target(slot) else { continue };
        t.assert_market_invariants().unwrap();
        let after = view(&t);
        assert_eq!(after.params, before.params, "{label}: shape");
        assert_eq!(after.oracle_price, before.oracle_price, "{label}: report");
        if !committed {
            assert_eq!(after.center, before.center, "{label}: an uncommitted move moved the center");
            assert_eq!(t.amm.concentrated_curve_cache, m.amm.concentrated_curve_cache, "{label}: an uncommitted move refit the curve");
            continue;
        }
        moved += 1;
        assert_eq!(after.center, candidate, "{label}: the center is not the modeled step");
        let deployed = bucket != (0, 0) && t.base_side.reserves.protected_recenter_reserve == 0 && t.quote_side.reserves.protected_recenter_reserve == 0;
        if deployed {
            // A funded bucket deploys whole into the inventory it prices.
            assert!(after.point.base_reserve >= before.point.base_reserve && after.point.quote_reserve >= before.point.quote_reserve, "{label}");
        } else {
            assert_eq!(after.point, before.point, "{label}: a recenter moved inventory");
        }
        assert_eq!(t.amm.concentrated_curve_cache, m.fit_curve(after.point, candidate).unwrap(), "{label}: not the curve fitted at the new center");
    }
    println!("recenters committed {moved} of {tried}");
    assert!(moved > 0, "no recenter committed of {tried}");
}

#[test]
fn ramp_steps_reshape_unchanged_inventory_on_schedule() {
    let mut ledger = Ledger::default();
    let mut rng = StdRng::seed_from_u64(seed() ^ 8);
    let mut steps = 0;
    for case in random_cases(8) {
        let mut m = case.m.clone();
        if m.base_side.reserves.protected_recenter_reserve > 0 || m.quote_side.reserves.protected_recenter_reserve > 0 {
            continue;
        }
        m.config.swap_fee_bps = m.config.swap_fee_bps.max(crate::constants::MIN_CONCENTRATED_SWAP_FEE_BPS);
        let current = m.config.amm.concentrated_curve_parameters().unwrap();
        let (amplification, core, fade) = loop {
            let shape = SHAPES[rng.gen_range(0..SHAPES.len())];
            if shape.0 * NAD != current.peak_amplification_nad {
                break shape;
            }
        };
        let slot = case.slot + 1;
        touch(&mut m, slot);
        let probes = probes(&m);
        let (vb, qb) = (view(&m), quotes(&m, slot, &probes));
        let update = MarketParameterUpdate::Concentration {
            peak_amplification_nad: amplification * NAD,
            core_half_width_bps: core,
            fade_width_bps: fade,
            ramp_duration_slots: crate::state::MIN_CONCENTRATION_RAMP_SLOTS,
        };
        let mut t = m.clone();
        if let Err(e) = t.execute_parameter_updates(&[update], slot) {
            println!("{} schedule ramp: refused {e:?}", case.label);
            continue;
        }
        // Executing the bundle only schedules the ramp: no price effect.
        let label = format!("{} schedule ramp to {amplification}x", case.label);
        let (va, qa) = (view(&t), quotes(&t, slot, &probes));
        assert_neutral(None, &label, &mut ledger, "operator: schedule ramp", &m, &t, &vb, &va, &probes, &qb, &qa, Allowance::EXACT);
        let mut slot = slot;
        for _ in 0..6 {
            slot += crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS * rng.gen_range(1..4);
            let ramp = t.amm.concentration_ramp;
            if !ramp.active {
                break;
            }
            let before = t.clone();
            let vb = view(&before);
            let funded = before.funded_reserve_value().unwrap();
            let Ok(stepped) = t.advance_concentration_ramp(slot) else { break };
            let va = view(&t);
            let label = format!("{} ramp step at {slot}", case.label);
            if !stepped {
                assert_eq!(va.params, vb.params, "{label}: a refused step changed the shape");
                assert_eq!(t.amm.concentrated_curve_cache, before.amm.concentrated_curve_cache, "{label}");
                continue;
            }
            steps += 1;
            let step_slot = slot.min(ramp.start_slot.saturating_add(crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS));
            let candidate = ramp.candidate(step_slot).unwrap();
            assert_eq!(va.params, candidate, "{label}: not the scheduled shape");
            assert_eq!(va.point, vb.point, "{label}: a ramp step moved inventory");
            assert_eq!(va.center, vb.center, "{label}: a ramp step moved the center");
            let mut fitted = before.clone();
            fitted.config.amm.set_concentrated_curve_parameters(candidate).unwrap();
            assert_eq!(t.amm.concentrated_curve_cache, fitted.fit_curve(vb.point, vb.center).unwrap(), "{label}: not the curve fitted in the new shape");
            assert!(t.funded_reserve_value().unwrap() >= funded, "{label}: an unfunded step");
            t.assert_market_invariants().unwrap();
        }
    }
    ledger.print("ramp");
    println!("ramp steps {steps}");
    assert!(steps > 0, "no ramp step applied");
}

/// A normalized-report fixture for `bind_oracle`.
struct Feed {
    key: Pubkey,
    owner: Pubkey,
    lamports: u64,
    data: Vec<u8>,
}

impl Feed {
    fn info(&mut self) -> AccountInfo<'_> {
        AccountInfo::new(&self.key, false, false, &mut self.lamports, &mut self.data, &self.owner, false, 0)
    }
}

/// An oracle report moves the guided mark as the bounded rule models,
/// `P' = N·exp(clamp(λ·ln(O'/N)))` at the unchanged native point: inside the
/// clamp `P' = P·(O'/O)^λ`. Inventory, shares, the center and the shape do
/// not move; a report at the same price changes nothing.
#[test]
fn oracle_reports_move_the_guided_mark_as_modeled() {
    use crate::oracle::{NormalizedOracleV1, NORMALIZED_ORACLE_MAGIC, NORMALIZED_ORACLE_V1};
    let mut checked = 0;
    for lambda in [2_500_u16, 5_000, 9_000, 9_990] {
        for (amplification, core, fade) in SHAPES {
            for moved_bps in [-500_i64, -100, 0, 100, 500] {
                let mut m = test_market(10_000_000_000, 10_000_000_000);
                m.base_side.asset_decimals = 6;
                m.quote_side.asset_decimals = 6;
                m.config.swap_fee_bps = 30;
                m.config.amm = AmmConfig {
                    peak_amplification_nad: amplification * NAD,
                    core_half_width_bps: core,
                    fade_width_bps: fade,
                    center_ema_half_life_ms: MIN_HALF_LIFE_MS,
                    volatility_half_life_ms: MIN_HALF_LIFE_MS,
                    ..AmmConfig::default()
                };
                *m.amm = AmmState::default();
                m.risk = Risk::default();
                m.prepare_amm_for_swap(0).unwrap();
                m.refresh_risk().unwrap();
                m.base_side.asset_mint = Pubkey::new_unique();
                m.quote_side.asset_mint = Pubkey::new_unique();
                let (provider, account) = (Pubkey::new_unique(), Pubkey::new_unique());
                m.oracle.policy = OraclePolicy {
                    format: NORMALIZED_ORACLE_V1,
                    provider,
                    base_account: account,
                    base_feed_id: [7; 32],
                    lambda_bps: lambda,
                    adjustment_cap_nad: 2 * NAD,
                    max_age_seconds: 30,
                    max_age_slots: 20,
                    max_confidence_bps: 100,
                    ..OraclePolicy::default()
                };
                let (base_mint, quote_mint) = (m.base_side.asset_mint, m.quote_side.asset_mint);
                let report = |price_nad: u64, sequence: u64| NormalizedOracleV1 {
                    magic: NORMALIZED_ORACLE_MAGIC,
                    feed_id: [7; 32],
                    base_mint,
                    quote_mint,
                    price_nad,
                    confidence_nad: 0,
                    publish_time: 990 + sequence as i64,
                    publish_slot: 90 + sequence,
                    sequence,
                    status: 1,
                }
                .try_to_vec()
                .unwrap();
                let clock = |slot: u64| Clock { slot, unix_timestamp: 1_000, ..Clock::default() };
                let mut feed = Feed { key: account, owner: provider, lamports: 1, data: report(NAD, 1) };
                m.bind_oracle(&[feed.info()], &clock(100)).unwrap();
                m.checkpoint_oracle_risk_depth(false).unwrap();
                m.refresh_risk_at_slot(100).unwrap();
                let before = view(&m);
                let o0 = m.oracle.runtime.observation().unwrap().price_e18;
                let price_nad = (NAD as i128 * (10_000 + i128::from(moved_bps)) / 10_000) as u64;
                feed.data = report(price_nad, 2);
                let mut t = m.clone();
                t.bind_oracle(&[feed.info()], &clock(101)).unwrap();
                let after = view(&t);
                let o1 = t.oracle.runtime.observation().unwrap().price_e18;
                let label = format!("lambda {lambda} amp {amplification} report {moved_bps:+} bps");
                assert_eq!(after.point, before.point, "{label}: a report moved inventory");
                assert_eq!(after.center, before.center, "{label}: a report moved the center");
                assert_eq!(after.params, before.params, "{label}: a report changed the shape");
                let (p0, p1) = (before.spot.unwrap().base_e18 as f64, after.spot.unwrap().base_e18 as f64);
                let modeled = p0 * (o1 as f64 / o0 as f64).powf(f64::from(lambda) / 10_000.0);
                if moved_bps == 0 {
                    assert_eq!(after.spot, before.spot, "{label}: an unchanged report moved the mark");
                } else {
                    let error = (p1 / modeled - 1.0).abs();
                    assert!(error < 1e-9, "{label}: mark {p1} vs modeled {modeled} (error {error:e})");
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
}

// ---------------------------------------------------------------------------
// Operator changes
// ---------------------------------------------------------------------------

/// Executing a timelocked bundle changes configuration, not the curve: fees,
/// the IRM, half-lives, outflow caps, the hLP funding limit and the junior
/// share keep the priced point, the center, the shape (a shape change is
/// only scheduled, see the ramp test) and the marginal price; every family
/// but fees keeps every quote too. A fee change changes what a trade pays,
/// not the price.
#[test]
fn operator_bundles_keep_the_price() {
    let mut ledger = Ledger::default();
    let mut rng = StdRng::seed_from_u64(seed() ^ 10);
    let mut ran = 0;
    for case in random_cases(10) {
        let slot = case.slot + 1;
        let mut m = case.m.clone();
        touch(&mut m, slot);
        let probes = probes(&m);
        let (vb, qb) = (view(&m), quotes(&m, slot, &probes));
        let mut fee = m.config.fee_profile();
        fee.base_fee_bps = [1_u16, 5, 30, 100][rng.gen_range(0..4)];
        let bundles: Vec<(&str, Vec<MarketParameterUpdate>)> = vec![
            ("fee", vec![MarketParameterUpdate::Fee(fee)]),
            (
                "outflow cap",
                vec![MarketParameterUpdate::OutflowCap { base_amount: rng.gen_range(1..u64::MAX / 2), quote_amount: rng.gen_range(1..u64::MAX / 2) }],
            ),
            ("tranche", vec![MarketParameterUpdate::Tranche { junior_income_share_bps: rng.gen_range(0..5_000) }]),
            ("hLP funding limit", vec![MarketParameterUpdate::DailyHlpFundingLimit { max_daily_hlp_funding_bps: rng.gen_range(1..3_000) }]),
        ];
        for (name, bundle) in bundles {
            let mut t = m.clone();
            if t.execute_parameter_updates(&bundle, slot).is_err() {
                continue;
            }
            t.assert_market_invariants().unwrap();
            let label = format!("{} operator {name}", case.label);
            let (va, qa) = (view(&t), quotes(&t, slot, &probes));
            if name == "fee" || name == "tranche" {
                // What a trade pays and how its fee is split change; the
                // price and depth do not. The fee split reaches the trader
                // through the hLP settlement rounding it pays first, which
                // nets the vaults' share of the fee (`trade_rounding`): at most
                // the base fee, valued at the start price, plus two atoms.
                assert_eq!(va.point, vb.point, "{label}: the point moved");
                assert_curve_function_kept(&label, &vb, &va);
                assert_price_kept(&label, &vb, &va, Allowance::EXACT);
                let fee_bps = u64::from(m.config.swap_fee_bps.max(t.config.swap_fee_bps));
                for ((probe, b), a) in probes.iter().zip(&qb).zip(&qa) {
                    let (Some(b), Some(a)) = (b, a) else { continue };
                    let fee_atoms = u64::try_from((u128::from(probe.amount) * u128::from(fee_bps)).div_ceil(10_000)).unwrap();
                    let mut tol = rounding_tolerance(&m, &vb, *probe, fee_atoms) + 2;
                    if name == "fee" {
                        // A new base fee changes the input the curve takes.
                        let fee = |bps: u16| u64::try_from((u128::from(probe.amount) * u128::from(bps)).div_ceil(10_000)).unwrap();
                        let (old_fee, new_fee) = (fee(m.config.swap_fee_bps), fee(t.config.swap_fee_bps));
                        tol += rounding_tolerance(&m, &vb, *probe, old_fee.abs_diff(new_fee));
                    }
                    assert!(b.out.abs_diff(a.out) <= tol, "{label}: {probe:?} quoted {} -> {} (fee bound {tol})", b.out, a.out);
                }
            } else {
                assert_neutral(None, &label, &mut ledger, &format!("operator: {name}"), &m, &t, &vb, &va, &probes, &qb, &qa, Allowance::EXACT);
            }
            ran += 1;
        }
    }
    ledger.print("operator");
    assert!(ran > cases(), "only {ran} bundles executed");
}

/// A ramp step's reprice is authorized at unchanged inventory
/// (`apply_concentrated_curve_parameter_update`), and retained surcharge
/// becomes priced depth only in the center move it funds. The step that
/// reaches CPMM releases the protected recenter bucket
/// (`release_protected_recenter_reserves`) into the unpriced remainder, so it
/// ends at the price the same schedule reaches on the same pool without the
/// bucket, within one fit's rounding. Priced at once, a one-sided bucket of
/// 1% of a side moved spot 99 bps and 0.1% moved it 10 bps at a scheduled
/// slot, a jump arbitrage collected from the LPs.
#[test]
fn a_ramp_step_that_releases_the_bucket_keeps_the_price() {
    let market = |bucket_base: u64, bucket_quote: u64| {
        let mut m = test_market(1_000_000_000_000, 1_000_000_000_000);
        m.base_side.asset_decimals = 6;
        m.quote_side.asset_decimals = 6;
        m.config.swap_fee_bps = 30;
        m.config.target_hlp_leverage_bps = 20_000;
        m.config.settlement_divergence_bps = 10_000;
        m.config.ema_half_life_ms = MIN_HALF_LIFE_MS;
        m.config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS;
        m.config.curve_depth_ema_half_life_ms = MIN_HALF_LIFE_MS;
        m.config.global_health_contribution_cap_bps = 15_000;
        m.config.amm = AmmConfig {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
            center_ema_half_life_ms: MIN_HALF_LIFE_MS,
            volatility_half_life_ms: MIN_HALF_LIFE_MS,
            adjustment_step_nad: NAD / 100,
            ..AmmConfig::default()
        };
        m.config.validate().unwrap();
        *m.amm = AmmState::default();
        m.risk = Risk::default();
        m.prepare_amm_for_swap(0).unwrap();
        m.refresh_risk().unwrap();
        m.credit_protected_recenter_reserve(MarketAsset::Base, bucket_base).unwrap();
        m.credit_protected_recenter_reserve(MarketAsset::Quote, bucket_quote).unwrap();
        m
    };
    let to_cpmm = MarketParameterUpdate::Concentration {
        peak_amplification_nad: NAD,
        core_half_width_bps: 0,
        fade_width_bps: 0,
        ramp_duration_slots: crate::state::MIN_CONCENTRATION_RAMP_SLOTS,
    };
    let mut failures = Vec::new();
    let mut released = 0;
    // Buckets of 1%, 0.1% and 0.01% of one side of a 1M-a-side pool, and a
    // balanced one.
    for (bucket_base, bucket_quote) in [(10_000_000_000_u64, 0_u64), (0, 1_000_000_000), (100_000_000, 0), (10_000_000_000, 10_000_000_000)] {
        // The same schedule on the same pool without a bucket: its steps
        // are the ramp's authorized reprice at unchanged inventory.
        let (mut t, mut twin) = (market(bucket_base, bucket_quote), market(0, 0));
        t.execute_parameter_updates(&[to_cpmm.clone()], 1).unwrap();
        twin.execute_parameter_updates(&[to_cpmm.clone()], 1).unwrap();
        let mut slot = 2;
        while t.amm.concentration_ramp.active {
            slot += crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS;
            let had = t.base_side.reserves.protected_recenter_reserve + t.quote_side.reserves.protected_recenter_reserve;
            let before = view(&t);
            let stepped = t.advance_concentration_ramp(slot).unwrap();
            assert_eq!(twin.advance_concentration_ramp(slot).unwrap(), stepped, "the bucket changed the schedule");
            if !stepped || had == 0 {
                continue;
            }
            if t.base_side.reserves.protected_recenter_reserve + t.quote_side.reserves.protected_recenter_reserve == 0 {
                released += 1;
                let (after, authorized) = (view(&t), view(&twin));
                // Without hLP vaults the inventory still covers the point:
                // the step prices exactly what the twin's step prices.
                assert_eq!(after.point, authorized.point, "bucket ({bucket_base}, {bucket_quote}): the release changed the priced point");
                assert_eq!(after.cache, authorized.cache, "bucket ({bucket_base}, {bucket_quote}): not the twin's curve");
                assert_eq!(after.point, before.point, "bucket ({bucket_base}, {bucket_quote}): the release moved the point");
                let (b, a, w) = (before.spot.unwrap().base_e18, after.spot.unwrap().base_e18, authorized.spot.unwrap().base_e18);
                let moved_bps = (a as f64 / w as f64 - 1.0) * 1e4;
                println!(
                    "bucket ({bucket_base}, {bucket_quote}) on 1e12 atoms a side: the release step ends {moved_bps:+.3} bps from the ramp's own step (spot {b} -> {a}, without the bucket {w}), point {:?} -> {:?}",
                    before.point, after.point
                );
                if a.abs_diff(w) > price_tolerance(w, &authorized.point, Allowance::steps(&t, 1, 1, 0)) {
                    failures.push(format!("bucket ({bucket_base}, {bucket_quote}): {moved_bps:+.3} bps"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "the release moved the price: {}", failures.join("; "));
    assert_eq!(released, 4, "every bucket is released by the step that reaches CPMM");
}

/// Random markets (decimals, prices, oracle weights, hLP vaults, unpriced
/// remainders, loans) holding a bucket of 0.1% to 5% of a side, on one side
/// or both, ramped to CPMM: the step that releases the bucket fits the CPMM
/// curve at the point before it, scaled down its price ray only where the
/// inventory left no longer covers it (a one-sided release revalues the hLP
/// vaults' opposite claims), so the bucket moves no price and adds no depth.
#[test]
fn ramp_steps_that_release_a_held_bucket_keep_the_price() {
    let mut rng = StdRng::seed_from_u64(seed() ^ 12);
    let (mut released, mut scaled) = (0, 0);
    for case in random_cases(12) {
        let mut m = case.m.clone();
        if m.config.amm.concentrated_curve_parameters().unwrap().is_cpmm() {
            continue;
        }
        let slot = case.slot + 1;
        touch(&mut m, slot);
        let share_bps = [10_u128, 100, 500][rng.gen_range(0..3)];
        let sides = rng.gen_range(0..3);
        for (asset, held) in [(MarketAsset::Base, sides != 1), (MarketAsset::Quote, sides != 0)] {
            if held {
                let amount = u64::try_from(m.side(asset).reserves.live_reserve / 10_000 * share_bps).unwrap();
                m.credit_protected_recenter_reserve(asset, amount).unwrap();
            }
        }
        let to_cpmm = MarketParameterUpdate::Concentration {
            peak_amplification_nad: NAD,
            core_half_width_bps: 0,
            fade_width_bps: 0,
            ramp_duration_slots: crate::state::MIN_CONCENTRATION_RAMP_SLOTS,
        };
        let mut t = m.clone();
        if let Err(e) = t.execute_parameter_updates(&[to_cpmm], slot) {
            println!("{} schedule ramp: refused {e:?}", case.label);
            continue;
        }
        let mut slot = slot;
        while t.amm.concentration_ramp.active {
            slot += crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS;
            let before = t.clone();
            let vb = view(&before);
            let held = before.base_side.reserves.protected_recenter_reserve + before.quote_side.reserves.protected_recenter_reserve;
            let Ok(stepped) = t.advance_concentration_ramp(slot) else { break };
            if !stepped || held == 0 || t.base_side.reserves.protected_recenter_reserve + t.quote_side.reserves.protected_recenter_reserve > 0 {
                continue;
            }
            released += 1;
            let va = view(&t);
            let label = format!("{} bucket {share_bps} bps sides {sides}: release step at {slot}", case.label);
            assert!(va.params.is_cpmm(), "{label}: released before CPMM");
            assert_eq!(va.center, vb.center, "{label}: the step moved the center");
            let kept = vb.point.within_inventory(va.inventory).unwrap();
            scaled += usize::from(kept != vb.point);
            assert_eq!(va.point, kept, "{label}: priced {:?}, not the point before {:?} within the inventory {:?}", va.point, vb.point, va.inventory);
            let mut fitted = before.clone();
            fitted.config.amm.set_concentrated_curve_parameters(va.params).unwrap();
            assert_eq!(t.amm.concentrated_curve_cache, fitted.fit_curve(kept, vb.center).unwrap(), "{label}: not the CPMM curve at the kept point");
            t.assert_market_invariants().unwrap();
        }
    }
    println!("bucket releases {released}, scaled down by the inventory {scaled}");
    assert!(released > 0, "no ramp step released a bucket");
}

/// Beside hLP vaults a one-sided release revalues a vault's opposite claim at
/// the new reserve ratio, which can leave less ordinary inventory on the
/// other axis than the priced point holds. The step then prices the point
/// before it, scaled down its ray to that inventory: the price stays, and
/// the bucket adds no depth.
#[test]
fn a_release_beside_hlp_vaults_keeps_the_price() {
    let to_cpmm = MarketParameterUpdate::Concentration {
        peak_amplification_nad: NAD,
        core_half_width_bps: 0,
        fade_width_bps: 0,
        ramp_duration_slots: crate::state::MIN_CONCENTRATION_RAMP_SLOTS,
    };
    let (mut released, mut scaled) = (0, 0);
    for (base_hlp, quote_hlp) in [(300_000_u64, 0_u64), (0, 300_000), (300_000, 300_000)] {
        // 1% of a side, on one side or both.
        for (bucket_base, bucket_quote) in [(10_000_000_000_u64, 0_u64), (0, 10_000_000_000), (10_000_000_000, 10_000_000_000)] {
            let label = format!("hLP ({base_hlp}, {quote_hlp}), bucket ({bucket_base}, {bucket_quote})");
            let mut t = hlp_pool_6(4, base_hlp, quote_hlp);
            t.config.ema_half_life_ms = MIN_HALF_LIFE_MS;
            t.config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS;
            t.config.curve_depth_ema_half_life_ms = MIN_HALF_LIFE_MS;
            t.config.global_health_contribution_cap_bps = 15_000;
            t.config.validate().unwrap();
            t.credit_protected_recenter_reserve(MarketAsset::Base, bucket_base).unwrap();
            t.credit_protected_recenter_reserve(MarketAsset::Quote, bucket_quote).unwrap();
            t.execute_parameter_updates(&[to_cpmm.clone()], 1).unwrap();
            let mut slot = 1;
            while t.amm.concentration_ramp.active {
                slot += crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS;
                let before = t.clone();
                let vb = view(&before);
                let held = before.base_side.reserves.protected_recenter_reserve + before.quote_side.reserves.protected_recenter_reserve;
                let stepped = t.advance_concentration_ramp(slot).unwrap();
                if !stepped || held == 0 || t.base_side.reserves.protected_recenter_reserve + t.quote_side.reserves.protected_recenter_reserve > 0 {
                    continue;
                }
                released += 1;
                let va = view(&t);
                let kept = vb.point.within_inventory(va.inventory).unwrap();
                scaled += usize::from(kept != vb.point);
                println!("{label}: point {:?} -> {:?}, inventory {:?}", vb.point, va.point, va.inventory);
                assert_eq!(va.point, kept, "{label}: not the point before within the inventory");
                let mut fitted = before.clone();
                fitted.config.amm.set_concentrated_curve_parameters(va.params).unwrap();
                assert_eq!(t.amm.concentrated_curve_cache, fitted.fit_curve(kept, vb.center).unwrap(), "{label}: not the CPMM curve at the kept point");
                // The CPMM price at the point before, which the kept point's
                // ray carries up to its floored coordinate.
                let authorized = SpotPrices::from_reserves(vb.point.base_reserve, vb.point.quote_reserve).unwrap().base_e18;
                let spot = va.spot.unwrap().base_e18;
                assert!(
                    spot.abs_diff(authorized) <= price_tolerance(authorized, &va.point, Allowance { base_nad: 1, quote_nad: 1 }),
                    "{label}: spot {spot} vs {authorized} at the point before"
                );
                t.assert_market_invariants().unwrap();
            }
        }
    }
    println!("releases {released}, scaled down by the hLP split {scaled}");
    assert_eq!(released, 9, "every bucket is released by the step that reaches CPMM");
    assert!(scaled > 0, "no release was scaled down by the hLP split");
}

/// The operator's controller update on a CPMM market releases a held bucket
/// by the same rule: into the unpriced remainder, so the executed bundle
/// keeps the priced point, the curve and the price exactly, and the bucket
/// becomes LP principal that the depth refill prices with trading fees.
#[test]
fn a_controller_update_that_releases_the_bucket_keeps_the_price() {
    for (bucket_base, bucket_quote) in [(10_000_000_000_u64, 0_u64), (0, 10_000_000_000), (10_000_000_000, 10_000_000_000)] {
        let mut m = test_market(1_000_000_000_000, 1_000_000_000_000);
        m.base_side.asset_decimals = 6;
        m.quote_side.asset_decimals = 6;
        m.config.swap_fee_bps = 30;
        m.config.target_hlp_leverage_bps = 20_000;
        m.config.settlement_divergence_bps = 10_000;
        m.config.ema_half_life_ms = MIN_HALF_LIFE_MS;
        m.config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS;
        m.config.curve_depth_ema_half_life_ms = MIN_HALF_LIFE_MS;
        m.config.global_health_contribution_cap_bps = 15_000;
        m.config.amm = AmmConfig {
            center_ema_half_life_ms: MIN_HALF_LIFE_MS,
            volatility_half_life_ms: MIN_HALF_LIFE_MS,
            adjustment_step_nad: NAD / 100,
            ..AmmConfig::default()
        };
        m.config.validate().unwrap();
        assert!(m.config.amm.concentrated_curve_parameters().unwrap().is_cpmm());
        *m.amm = AmmState::default();
        m.risk = Risk::default();
        m.prepare_amm_for_swap(0).unwrap();
        m.refresh_risk().unwrap();
        m.credit_protected_recenter_reserve(MarketAsset::Base, bucket_base).unwrap();
        m.credit_protected_recenter_reserve(MarketAsset::Quote, bucket_quote).unwrap();
        let before = view(&m);
        let mut t = m.clone();
        t.execute_parameter_updates(&[MarketParameterUpdate::CenterController { adjustment_step_nad: NAD / 1_000 }], 1).unwrap();
        t.assert_market_invariants().unwrap();
        let after = view(&t);
        let label = format!("bucket ({bucket_base}, {bucket_quote})");
        assert_eq!(t.base_side.reserves.protected_recenter_reserve + t.quote_side.reserves.protected_recenter_reserve, 0, "{label}: not released");
        assert_eq!(t.curve_reserve(MarketAsset::Base).unwrap(), m.curve_reserve(MarketAsset::Base).unwrap() + bucket_base, "{label}");
        assert_eq!(t.curve_reserve(MarketAsset::Quote).unwrap(), m.curve_reserve(MarketAsset::Quote).unwrap() + bucket_quote, "{label}");
        assert_eq!(after.point, before.point, "{label}: the release changed the priced point");
        assert_eq!(after.cache, before.cache, "{label}: the release changed the curve");
        let (b, a) = (before.spot.unwrap(), after.spot.unwrap());
        assert_eq!((a.base_e18, a.quote_e18), (b.base_e18, b.quote_e18), "{label}: the release moved the price");
    }
}

// ---------------------------------------------------------------------------
// Sequences, and markets with no price
// ---------------------------------------------------------------------------

/// Random interleavings of every family above on one market across slots:
/// each transition is checked against the state right before it, so the
/// price over a sequence moves only by the swaps' own endpoints and refill
/// steps.
#[test]
fn random_interleavings_keep_every_frame() {
    let mode = if verify_charges() { "verified" }
        else if std::env::var("PI_EQUAL_NET").as_deref() == Ok("1") { "net" }
        else { "strict" };
    eprintln!("PI_RUN mode={mode} seed={} cases={}", seed(), cases());
    let mut ledger = Ledger::default();
    let mut rng = StdRng::seed_from_u64(seed() ^ 11);
    let all: Vec<Op> = NEUTRAL_OPS.iter().chain(SHARE_OPS.iter()).chain(LOSS_OPS.iter()).copied().collect();
    let mut ran = std::collections::BTreeMap::<String, usize>::new();
    for mut case in random_cases(11) {
        for _ in 0..30 {
            case.slot += if rng.gen_bool(0.1) { rng.gen_range(1_000..500_000) } else { rng.gen_range(0..3) };
            if rng.gen_bool(0.3) {
                // A swap, checked at its endpoint.
                touch(&mut case.m, case.slot);
                let asset_in = if rng.gen_bool(0.5) { MarketAsset::Base } else { MarketAsset::Quote };
                let v = view(&case.m);
                if v.wiped || !v.initialized {
                    continue;
                }
                let coordinate = match asset_in {
                    MarketAsset::Base => v.point.base_reserve,
                    MarketAsset::Quote => v.point.quote_reserve,
                } / atom_nad(&case.m, asset_in);
                let amount = u64::try_from(coordinate / [1_000_u128, 50, 10][rng.gen_range(0..3)]).unwrap_or(0).max(1);
                let label = format!("{} slot {} swap {asset_in:?} {amount}", case.label, case.slot);
                if let Some(checked) = check_swap(&label, &mut ledger, &case.m, case.slot, asset_in, amount) {
                    case.m = if rng.gen_bool(0.5) { checked.off } else { checked.on.unwrap_or(checked.off) };
                    *ran.entry("Swap".into()).or_default() += 1;
                }
                continue;
            }
            let op = all[rng.gen_range(0..all.len())];
            if run(op, &mut case, &mut ledger, &mut rng) {
                *ran.entry(format!("{op:?}")).or_default() += 1;
            }
        }
        case.m.assert_market_invariants().unwrap();
        case.m.assert_interest_ledgers().unwrap();
    }
    ledger.print("interleavings");
    println!("{ran:?}");
    assert!(ran.len() >= 12, "only {} families ran: {ran:?}", ran.len());
}

/// The last LP's exit empties the pool: no curve, no price, no trade, and
/// the next deposit is a first deposit priced by the launch rule (its own
/// ratio on a native market), not by anything the departed LPs left (the
/// `MIN_LIQUIDITY` reset clears the remainder, the launch price and the
/// oracle ceiling).
#[test]
fn an_emptied_pool_has_no_price_until_a_first_deposit_sets_one() {
    for (base, quote) in [(1_000_000_u64, 1_000_000_u64), (5_000_000, 20_000_000)] {
        let mut m = test_market(base, quote);
        m.config.swap_fee_bps = 30;
        // An unpriced remainder from a loss, to show the reset clears it.
        let mut position = seed_position(&mut m, MarketAsset::Quote, quote / 10, base / 10 * 95 / 100);
        next_slot_principal(&mut m);
        m.refresh_risk_at_slot(1).unwrap();
        emergency_at(&mut m, &mut position, MarketAsset::Quote, 1).unwrap();
        assert!(m.amm.hlp_funding_quote_pricing_offset_nad != 0 || m.amm.hlp_funding_base_pricing_offset_nad != 0);
        let all = m.base_side.shares.srlp_supply - crate::constants::MIN_LIQUIDITY - m.tranches.junior_reserve_shares;
        m.remove_liquidity(all).unwrap();
        m.finalize_amm_transition_and_observe_risk(2).unwrap();
        assert!(!m.amm.initialized && m.awaits_first_liquidity());
        assert_eq!((m.amm.hlp_funding_base_pricing_offset_nad, m.amm.hlp_funding_quote_pricing_offset_nad), (0, 0));
        assert!(!matches!(m.current_concentrated_spot_price_e18(), Ok(Some(_))), "an empty pool kept a price");
        let refused = SwapRequest { current_slot: 3, current_unix_timestamp: 0, asset_in: MarketAsset::Base, reserve_credit: 1_000, protocol_fee_bps: 0 }
            .prepare(&mut m.clone());
        assert!(refused.is_err(), "an empty pool traded");
        // A first deposit at 1:3 sets 1:3, whatever the dust's ratio.
        m.add_liquidity(100_000, 300_000).unwrap();
        m.finalize_amm_transition_and_observe_risk(3).unwrap();
        let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        let expected = 3 * PRICE_SCALE;
        assert!(rel_e18(spot, expected) <= PRICE_SCALE / 100_000, "relaunch at {spot}, deposit ratio {expected}");
        m.assert_market_invariants().unwrap();
    }
}

/// A market with an interest deficit has no curve: it never trades or takes
/// deposits again, and risk keeps its last observation, so positions are
/// valued, and liquidated, at the price before the deficit. Exits, repayment
/// and collateral moves still run and none of them changes that
/// observation.
#[test]
fn a_wiped_market_keeps_its_last_observation() {
    const UNIT: u64 = 1_000_000;
    let mut m = Market::current_layout();
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.debt.base_borrow_index_nad = u128::from(NAD);
    m.debt.quote_borrow_index_nad = u128::from(NAD);
    m.add_liquidity(1_000_000 * UNIT, 1_000_000 * UNIT).unwrap();
    *m.amm = AmmState::default();
    m.prepare_amm_for_swap(1).unwrap();
    m.risk.base_price_ema_e18 = PRICE_SCALE;
    m.risk.quote_price_ema_e18 = PRICE_SCALE;
    m.observe_current_risk(1).unwrap();
    // A borrower of most of the quote cash, 150% interest, no recovery.
    let mut survivor = BorrowPosition::default();
    survivor.clear_liquidation_auction();
    m.deposit_collateral(&mut survivor, MarketAsset::Base, 400_000 * UNIT).unwrap();
    m.borrow(&mut survivor, MarketAsset::Quote, 50_000 * UNIT, 0, 1).unwrap();
    let mut a = BorrowPosition::default();
    a.clear_liquidation_auction();
    m.deposit_collateral(&mut a, MarketAsset::Base, 3_000_000 * UNIT).unwrap();
    for amount in [200_000, 175_000, 175_000] {
        m.borrow(&mut a, MarketAsset::Quote, amount * UNIT, 0, 1).unwrap();
    }
    let before = m.public_unpaid_interest(MarketAsset::Quote).unwrap();
    m.debt.quote_borrow_index_nad = m.debt.quote_borrow_index_nad * 25_000 / 10_000;
    let accrued = m.public_unpaid_interest(MarketAsset::Quote).unwrap() - before;
    m.quote_side.reserves.live_reserve += accrued;
    m.recognize_accrued_interest(MarketAsset::Quote).unwrap();
    let removed = m.debt.fixed_debt_reduction_for_shares(MarketAsset::Quote, a.fixed_quote_shares).unwrap();
    m.debt.fixed_quote_shares -= a.fixed_quote_shares;
    m.debt.fixed_quote_principal -= a.fixed_quote_principal;
    a.fixed_quote_shares = 0;
    a.fixed_quote_principal = 0;
    a.base_collateral = 0;
    m.reconcile_global_health_contribution(&mut a, MarketAsset::Quote, crate::state::HealthContribution::default()).unwrap();
    m.settle_public_debt(MarketAsset::Quote, 0, 0, removed).unwrap();
    assert!(m.curve_wiped(), "the fixture needs a deficit");
    let observation = |m: &Market| {
        (m.risk.cached_spot_base_price_e18, m.risk.cached_spot_quote_price_e18, m.risk.base_price_ema_e18, m.risk.quote_price_ema_e18)
    };
    let last = observation(&m);
    // No curve: no price, no trade, no deposit.
    m.update_at_slot(2).unwrap();
    assert_eq!(observation(&m), last, "the wiped checkpoint moved the observation");
    assert!(view(&m).spot.is_none());
    for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
        let refused = SwapRequest { current_slot: 2, current_unix_timestamp: 0, asset_in, reserve_credit: UNIT, protocol_fee_bps: 0 }
            .prepare(&mut m.clone());
        assert!(refused.is_err(), "a wiped market traded");
    }
    assert!(m.clone().add_liquidity(UNIT, UNIT).is_err(), "a wiped market took a deposit");
    // Exits, repayment and collateral moves run and keep the observation.
    let repay = m.fixed_repayment_for_max(&survivor, MarketAsset::Quote, 10_000 * UNIT).unwrap().cash_repaid;
    m.repay_with_finalization_and_fee(&mut survivor, MarketAsset::Quote, repay, fee(), Some(2)).unwrap();
    assert_eq!(observation(&m), last, "repayment moved the observation");
    m.remove_liquidity(10_000 * UNIT).unwrap();
    m.finalize_amm_transition_and_observe_risk(2).unwrap();
    assert_eq!(observation(&m), last, "an exit moved the observation");
    m.deposit_collateral(&mut survivor, MarketAsset::Base, UNIT).unwrap();
    m.update_at_slot(3).unwrap();
    assert_eq!(observation(&m), last, "a later checkpoint moved the observation");
    m.assert_market_invariants().unwrap();
    m.assert_interest_ledgers().unwrap();
}

/// A fee-free swap on a native curve moves along one curve: the rest of a
/// trade continues where its first part ended, `out(a) + out'(b) = out(a + b)`
/// up to the floors of the three quotes (three atoms) and the refit at the
/// split point (`REFIT_E18` of the output).
#[test]
fn a_swap_moves_along_its_own_curve() {
    let mut checked = 0;
    for (amplification, core, fade) in SHAPES {
        for (base_atoms, quote_atoms) in [(1_000_000_000_u64, 1_000_000_000_u64), (5_000_000_000, 200_000_000)] {
            let mut m = test_market(base_atoms, quote_atoms);
            m.config.amm = AmmConfig {
                peak_amplification_nad: amplification * NAD,
                core_half_width_bps: core,
                fade_width_bps: fade,
                center_ema_half_life_ms: MIN_HALF_LIFE_MS,
                volatility_half_life_ms: MIN_HALF_LIFE_MS,
                ..AmmConfig::default()
            };
            *m.amm = AmmState::default();
            m.risk = Risk::default();
            m.prepare_amm_for_swap(0).unwrap();
            m.refresh_risk().unwrap();
            touch(&mut m, 1);
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                let side = match asset_in {
                    MarketAsset::Base => base_atoms,
                    MarketAsset::Quote => quote_atoms,
                };
                for (amount, split) in [(side / 1_000, 3_u64), (side / 20, 2), (side / 5, 5)] {
                    let first = amount / split;
                    let whole = quote(&m, 1, Probe { asset_in, amount }).unwrap().out;
                    let (mid, q1) = settle_swap(&m, 1, asset_in, first, false).unwrap();
                    let rest = quote(&mid, 1, Probe { asset_in, amount: amount - first }).unwrap().out;
                    let tol = 3 + crate::math::mul_div_ceil_u128(u128::from(whole), REFIT_E18, PRICE_SCALE).unwrap() as u64;
                    let label = format!("amp {amplification} {base_atoms}x{quote_atoms} {asset_in:?} {amount} in {split}");
                    assert!((q1.amount_out + rest).abs_diff(whole) <= tol, "{label}: {} + {rest} vs {whole}", q1.amount_out);
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0);
}

/// A spot swap ends at its quoted end price (`AmmSwapQuote::reserve_end_price_e18`),
/// also when its hLP rebuild pays accrued funding: the plan prices the final
/// point at the spot before the payment, scaled into the inventory left
/// (`ConcentratedHlpTransition::with_pricing_point`, "paid funding is never
/// priced as reserve the pool still holds"), so the payment becomes unpriced
/// remainder. Up to a year of funding on 10% vaults, dynamic fees and lent
/// cash: the settled spot is the quoted end exactly once funding is paid
/// (the refit read is within `REFIT_E18` otherwise). With the refill on, the
/// same swap's step may then price that remainder within its funding
/// (`check_swap`).
#[test]
fn a_swap_that_pays_hlp_funding_ends_at_its_quoted_price() {
    let mut failures = Vec::new();
    for elapsed in [0_u64, 216_000, 6_480_000, 78_840_000] {
        for (target, amplification, dynamic, lent) in [
            (MarketAsset::Quote, 1_u64, false, false),
            (MarketAsset::Base, 1, false, false),
            (MarketAsset::Quote, 4, false, false),
            (MarketAsset::Quote, 1, true, false),
            (MarketAsset::Quote, 1, false, true),
            (MarketAsset::Quote, 1, true, true),
        ] {
            let mut m = test_market(1_000_000_000_000, 1_000_000_000);
            m.base_side.asset_decimals = 8;
            m.quote_side.asset_decimals = 6;
            m.config.swap_fee_bps = 30;
            m.config.target_hlp_leverage_bps = 20_000;
            m.config.settlement_divergence_bps = 10_000;
            m.config.ema_half_life_ms = MIN_HALF_LIFE_MS;
            m.config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS;
            m.config.curve_depth_ema_half_life_ms = MIN_HALF_LIFE_MS;
            m.config.global_health_contribution_cap_bps = 15_000;
            m.config.amm = AmmConfig {
                peak_amplification_nad: amplification * NAD,
                core_half_width_bps: if amplification > 1 { 100 } else { 0 },
                fade_width_bps: if amplification > 1 { 400 } else { 0 },
                center_ema_half_life_ms: MIN_HALF_LIFE_MS,
                volatility_half_life_ms: MIN_HALF_LIFE_MS,
                adjustment_step_nad: if amplification > 1 { NAD / 100 } else { 0 },
                volatility_shock_cap_nad: if dynamic { NAD / 10 } else { 0 },
                volatility_cap_nad: if dynamic { NAD } else { 0 },
                divergence_fee_coefficient_nad: if dynamic { 10 * NAD } else { 0 },
                volatility_fee_coefficient_nad: if dynamic { NAD / 10 } else { 0 },
                ..AmmConfig::default()
            };
            *m.amm = AmmState::default();
            m.risk = Risk::default();
            m.prepare_amm_for_swap(0).unwrap();
            m.refresh_risk().unwrap();
            m.synchronize_tranche_income();
            let amount = m.side(target).reserves.cash_reserve / 10;
            m.deposit_hlp_backing(target, amount).unwrap();
            m.finalize_amm_transition_and_observe_risk(0).unwrap();
            if lent {
                // Quote cash lent to a public borrower.
                let mut position = BorrowPosition::default();
                position.clear_liquidation_auction();
                let debt = m.side(MarketAsset::Quote).reserves.cash_reserve / 12;
                let collateral = other_side_atoms(&m, MarketAsset::Quote, debt) * 3;
                m.deposit_collateral(&mut position, MarketAsset::Base, collateral).unwrap();
                m.borrow(&mut position, MarketAsset::Quote, debt, 0, 0).unwrap();
                m.finalize_amm_transition(0).unwrap();
                m.refresh_risk_at_slot(0).unwrap();
            }
            let slot = 1 + elapsed;
            m.accrue_interest_to_slot(slot).unwrap();
            m.update_at_slot(slot).unwrap();
            touch(&mut m, slot);
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                let input = m.side(asset_in).reserves.cash_reserve / 50;
                let Some((t, sq)) = settle_swap(&m, slot, asset_in, input, false) else { continue };
                let spot = view(&t).spot.unwrap().base_e18;
                let gap = rel_e18(spot, sq.reserve_end_price_e18);
                let label = format!("{target:?} vault, amp {amplification}, dyn {dynamic}, lent {lent}, {elapsed} slots of funding, {asset_in:?} in");
                println!("{label}: settled {spot} vs quoted end {} ({:.3e} relative)", sq.reserve_end_price_e18, gap as f64 / 1e18);
                if gap > REFIT_E18 {
                    failures.push(format!("{label}: {:.3e}", gap as f64 / 1e18));
                }
            }
        }
    }
    assert!(failures.is_empty(), "swaps settled past their quoted end: {}", failures.join("; "));
}



/// An hLP exit keeps the priced point (class K) with an unpriced remainder on
/// either axis, from a freshly rebuilt hedge: exits of a tenth, a quarter and
/// half of a 30% vault after a 40% write-off move six-decimal pools by
/// rounding only (1e-12 of the ordinary inventory's value).
/// `an_hlp_exit_after_interleaved_losses_keeps_the_price` is the state
/// where it does not hold.
#[test]
fn an_hlp_exit_with_an_unpriced_remainder_keeps_the_price() {
    let mut failures = Vec::new();
    for amplification in [1_u64, 4] {
        for (target, hlp) in [(MarketAsset::Quote, (0_u64, 300_000_u64)), (MarketAsset::Base, (300_000, 0))] {
            for loss in [None, Some(MarketAsset::Quote), Some(MarketAsset::Base)] {
                let mut m = hlp_pool_6(amplification, hlp.0, hlp.1);
                if let Some(debt_asset) = loss {
                    // A 40% write-off leaves the seized collateral unpriced.
                    let debt = m.side(debt_asset).reserves.cash_reserve * 2 / 5;
                    let Some(mut position) = try_seed_position(&mut m, debt_asset, debt, debt * 95 / 100) else { continue };
                    next_slot_principal(&mut m);
                    m.refresh_risk_at_slot(SLOT).unwrap();
                    if emergency_at(&mut m, &mut position, debt_asset, SLOT).is_err() {
                        continue;
                    }
                }
                let before = view(&m);
                let value = |v: &View| {
                    let p = v.spot.unwrap().base_e18;
                    // The ordinary inventory at the spot, in quote nad.
                    v.inventory.quote_reserve as f64 + v.inventory.base_reserve as f64 * p as f64 / PRICE_SCALE as f64
                };
                for part in [10_u64, 4, 2] {
                    let mut t = m.clone();
                    let receipts = vault(&t, target).hlp_supply / part;
                    if t.withdraw_single_sided(target, receipts).is_err() {
                        continue;
                    }
                    t.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                    let after = view(&t);
                    let (b, a) = (before.spot.unwrap().base_e18, after.spot.unwrap().base_e18);
                    let moved = (a as f64 / b as f64 - 1.0) * 1e4;
                    let lost = (value(&before) - value(&after)) / value(&before);
                    let label = format!("amp {amplification} {target:?} vault, loss on {loss:?} debt, exit 1/{part}");
                    println!(
                        "{label}: spot {moved:+.5} bps, ordinary inventory value {:+.3e} of itself, offsets ({}, {})",
                        -lost,
                        t.amm.hlp_funding_base_pricing_offset_nad,
                        t.amm.hlp_funding_quote_pricing_offset_nad
                    );
                    let slack = point_slack(&m, &before);
                    if b.abs_diff(a) > price_tolerance(b, &before.point, slack) {
                        failures.push(format!("{label}: {moved:+.5} bps"));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "hLP exits moved the price: {}", failures.join("; "));
}

/// `hlp_pool` with six-decimal tokens: 1M a side (10^12 atoms), 30 bps,
/// `base_hlp` and `quote_hlp` whole tokens of single-sided hLP entry.
pub(super) fn hlp_pool_6(amplification: u64, base_hlp: u64, quote_hlp: u64) -> Market {
    let mut m = test_market(1_000_000_000_000, 1_000_000_000_000);
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.config.swap_fee_bps = 30;
    m.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: if amplification > 1 { 100 } else { 0 },
        fade_width_bps: if amplification > 1 { 400 } else { 0 },
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        adjustment_step_nad: if amplification > 1 { NAD / 100 } else { 0 },
        ..AmmConfig::default()
    };
    *m.amm = AmmState::default();
    m.risk = Risk::default();
    m.prepare_amm_for_swap(0).unwrap();
    m.refresh_risk().unwrap();
    m.synchronize_tranche_income();
    m.config.target_hlp_leverage_bps = 20_000;
    m.config.settlement_divergence_bps = 10_000;
    for (asset, amount) in [(MarketAsset::Base, base_hlp), (MarketAsset::Quote, quote_hlp)] {
        if amount > 0 {
            m.deposit_hlp_backing(asset, amount * 1_000_000).unwrap();
            m.finalize_amm_transition_and_observe_risk(0).unwrap();
        }
    }
    m.assert_market_invariants().unwrap();
    m
}

/// An hLP entry and an immediate exit of the same receipts, in one slot,
/// never pay the round-tripper more than it put in, whatever remainder the
/// pool carries (`deposit_single_sided` prices receipts at the vault's NAV;
/// the exit pays the receipts' share at the curve).
#[test]
fn an_hlp_round_trip_never_pays_with_or_without_a_remainder() {
    let mut worst = f64::MIN;
    let mut ran = 0;
    for amplification in [1_u64, 4, 50] {
        for (target, hlp) in [(MarketAsset::Quote, (0_u64, 300_000_u64)), (MarketAsset::Base, (300_000, 0))] {
            for loss in [None, Some(MarketAsset::Quote), Some(MarketAsset::Base)] {
                let mut m = hlp_pool_6(amplification, hlp.0, hlp.1);
                if let Some(debt_asset) = loss {
                    let debt = m.side(debt_asset).reserves.cash_reserve * 2 / 5;
                    let Some(mut position) = try_seed_position(&mut m, debt_asset, debt, debt * 95 / 100) else { continue };
                    next_slot_principal(&mut m);
                    m.refresh_risk_at_slot(SLOT).unwrap();
                    if emergency_at(&mut m, &mut position, debt_asset, SLOT).is_err() {
                        continue;
                    }
                }
                for size in [10_000_u64, 100_000] {
                    let mut t = m.clone();
                    let deposit = size * 1_000_000;
                    let Ok(entry) = t.deposit_single_sided(target, deposit, 1) else { continue };
                    t.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                    let Ok(exit) = t.withdraw_single_sided(target, entry.hlp_amount) else { continue };
                    t.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                    let gain = exit.target_amount_out as f64 / deposit as f64 - 1.0;
                    worst = worst.max(gain);
                    ran += 1;
                    println!("amp {amplification} {target:?} vault, loss on {loss:?} debt, {size} in: out {} ({gain:+.3e})", exit.target_amount_out);
                    assert!(exit.target_amount_out <= deposit, "amp {amplification} {target:?} loss {loss:?} {size}: a round trip paid {gain:+.3e}");
                }
            }
        }
    }
    println!("round trips {ran}, best {worst:+.3e}");
    assert!(ran > 0);
}

/// Every hLP exit keeps the priced point (class K), whether or not it pays
/// funding. In this state, reached by random interleavings (a 50x curve, a
/// quote vault, remainders on both axes; `tests/fixtures/README.md`), an
/// external write-off has left the vaults' rebuild pending
/// (`write_off_recovery_exempt` = 62,898,004 on the quote vault; the next
/// swap rebuilds them) with the vault's settlement cached at 1.058 against a
/// spot of 1.0001. The exit, which pays no funding, changes the ordinary
/// inventory off the priced point's ray, far beyond its rounding (+51,981
/// base atoms, -13,672 quote atoms); the change stays unpriced remainder.
/// Passed into the priced point, it moved spot -3.85e-7. The value the stale
/// settlement moves (6.9e-6 of the ordinary inventory at spot, to the exiting
/// holder) is not a price effect and stays as it is.
#[test]
fn an_hlp_exit_after_interleaved_losses_keeps_the_price() {
    let bytes = include_bytes!("../fixtures/price-integrity-hlp-exit.bin");
    let m = <Market as AnchorDeserialize>::deserialize(&mut bytes.as_slice()).unwrap();
    let slot = 151_082;
    let vault = m.quote_hlp_vault;
    println!(
        "quote vault: srlp {} debt shares {} principal {} hlp {} residual {} exempt {} cached {}",
        vault.srlp_shares,
        vault.debt_shares,
        vault.debt_principal,
        vault.hlp_supply,
        vault.residual_exposure,
        vault.write_off_recovery_exempt,
        vault.cached_settlement_price_e18
    );
    let mut t = m.clone();
    t.accrue_interest_to_slot(slot).unwrap();
    t.update_at_slot(slot).unwrap();
    let before = view(&t);
    let kept = t.clone();
    let exit = t.withdraw_single_sided(MarketAsset::Quote, 250_000_000).unwrap();
    t.finalize_amm_transition_and_observe_risk(slot).unwrap();
    t.assert_market_invariants().unwrap();
    let after = view(&t);
    let value = |v: &View| {
        v.inventory.quote_reserve as f64 + v.inventory.base_reserve as f64 * v.spot.unwrap().base_e18 as f64 / PRICE_SCALE as f64
    };
    println!(
        "exit paid {} quote atoms, interest {}: spot {} -> {} ({:+.3e}), point {:?} -> {:?}, ordinary value {:+.3e}",
        exit.target_amount_out,
        exit.interest_paid,
        before.spot.unwrap().base_e18,
        after.spot.unwrap().base_e18,
        after.spot.unwrap().base_e18 as f64 / before.spot.unwrap().base_e18 as f64 - 1.0,
        before.point,
        after.point,
        value(&after) / value(&before) - 1.0
    );
    let probes = probes(&kept);
    let (qk, qa) = (quotes(&kept, slot, &probes), quotes(&t, slot, &probes));
    let mut ledger = Ledger::default();
    assert_loss(None, "hLP exit after interleaved losses", &mut ledger, "HlpWithdraw", &kept, &t, &before, &after, &probes, &qk, &qa);
}

/// Both exit paths (a base and a quote vault) keep the priced point while an
/// external flash close's vault rebuild is still pending: in the same slot as
/// the close, so no funding is owed and the exit pays none, as when the flash
/// keeper holds hLP and puts the close and the exit in one transaction. The
/// exit settles against the hedge the close left stale; what that changes in
/// the ordinary inventory stays unpriced remainder.
#[test]
fn hlp_exits_before_the_rebuilding_swap_keep_the_price() {
    let mut ledger = Ledger::default();
    let mut pending = 0;
    for amplification in [1_u64, 50] {
        for debt_asset in [MarketAsset::Quote, MarketAsset::Base] {
            for target in [MarketAsset::Quote, MarketAsset::Base] {
                let mut m = hlp_pool_6(amplification, 300_000, 300_000);
                let debt = m.side(debt_asset).reserves.cash_reserve * 2 / 5;
                let Some(mut position) = try_seed_position(&mut m, debt_asset, debt, debt * 95 / 100) else { continue };
                next_slot_principal(&mut m);
                m.refresh_risk_at_slot(SLOT).unwrap();
                if flash_external_at(&mut m, &mut position, debt_asset, SLOT).is_err() {
                    continue;
                }
                m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                if m.base_hlp_vault.write_off_recovery_exempt == 0 && m.quote_hlp_vault.write_off_recovery_exempt == 0 {
                    continue;
                }
                pending += 1;
                let before = view(&m);
                let mut t = m.clone();
                let receipts = vault(&t, target).hlp_supply / 4;
                let exit = t.withdraw_single_sided(target, receipts).unwrap();
                assert_eq!(exit.interest_paid, 0);
                t.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                t.assert_market_invariants().unwrap();
                let after = view(&t);
                let label = format!("amp {amplification}, flash close of a {debt_asset:?} debt, {target:?} vault exit of 1/4");
                println!(
                    "{label}: spot {:+.3e}, point {:?} -> {:?}, inventory {:?} -> {:?}",
                    after.spot.unwrap().base_e18 as f64 / before.spot.unwrap().base_e18 as f64 - 1.0,
                    before.point,
                    after.point,
                    before.inventory,
                    after.inventory
                );
                let probes = probes(&m);
                let (qk, qa) = (quotes(&m, SLOT, &probes), quotes(&t, SLOT, &probes));
                assert_loss(None, &label, &mut ledger, "HlpWithdraw", &m, &t, &before, &after, &probes, &qk, &qa);
            }
        }
    }
    ledger.print("hLP exits before the rebuild");
    assert!(pending > 0, "no flash close left a rebuild pending");
}

// ---------------------------------------------------------------------------
// srLP share moves beside hLP vaults and a held recenter bucket
// ---------------------------------------------------------------------------

/// One srLP entry or exit as its instruction runs it: the share move, then
/// the refit. Checks the class-S point right after the move: beside an hLP
/// vault, or with an unpriced remainder, the priced point is the point before
/// scaled by the ordinary owners and kept within the inventory left
/// (`scale_hlp_pricing_point`), exactly; otherwise it is the reserves, which
/// the move scales on their own ray. Then the price after the refit, within
/// the share-move allowance. Returns the market after it, the spot move in
/// basis points and what failed. `None`: the move was refused.
fn srlp_share_move(label: &str, m: &Market, slot: u64, f: impl FnOnce(&mut Market) -> Result<()>) -> Option<(Market, f64, Vec<String>)> {
    let before = view(m);
    let mut t = m.clone();
    f(&mut t).ok()?;
    let mut failures = Vec::new();
    let moved = view(&t);
    let vaults = !(m.base_hlp_vault.holds_nothing() && m.quote_hlp_vault.holds_nothing());
    let remainder = m.amm.hlp_funding_base_pricing_offset_nad != 0 || m.amm.hlp_funding_quote_pricing_offset_nad != 0;
    let expected = if vaults || remainder {
        let scale = |value: u128| crate::math::mul_div_u128(value, u128::from(moved.owners), u128::from(before.owners)).unwrap();
        ConcentratedCurvePoint { base_reserve: scale(before.point.base_reserve), quote_reserve: scale(before.point.quote_reserve) }
            .within_inventory(moved.inventory)
            .unwrap()
    } else {
        moved.inventory
    };
    if moved.point != expected {
        failures.push(format!("{label}: priced {:?}, expected {expected:?} (inventory {:?})", moved.point, moved.inventory));
    }
    t.finalize_amm_transition_and_observe_risk(slot).unwrap();
    t.assert_market_invariants().unwrap_or_else(|e| panic!("{label}: invariants {e:?}"));
    let after = view(&t);
    let allow = if vaults { point_slack(m, &before) } else { Allowance::steps(m, 1, 1, 4) };
    // An exit leaves a smaller point, where the same atoms weigh more; the
    // refit reads the spot of another fit of the same ray (`REFIT_E18`).
    let smaller = ConcentratedCurvePoint {
        base_reserve: before.point.base_reserve.min(after.point.base_reserve),
        quote_reserve: before.point.quote_reserve.min(after.point.quote_reserve),
    };
    let (b, a) = (before.spot.unwrap(), after.spot.unwrap());
    for (x, y) in [(b.base_e18, a.base_e18), (b.quote_e18, a.quote_e18)] {
        let tol = price_tolerance(x, &smaller, allow).max(crate::math::mul_div_ceil_u128(x, REFIT_E18, PRICE_SCALE).unwrap());
        if x.abs_diff(y) > tol {
            failures.push(format!("{label}: spot {x} -> {y} (allowance {tol})"));
        }
    }
    Some((t, (a.base_e18 as f64 / b.base_e18 as f64 - 1.0) * 1e4, failures))
}

/// An srLP entry pays for its slice of a held recenter bucket by taking fewer
/// shares (`preview_add_liquidity`), so the existing holders own the
/// difference on both axes. Beside an hLP vault, the vault's slice of it on
/// its borrowed asset is not hedged and the hLP split books it as vault
/// equity at the reserve ratio (`HlpCurveBasis::from_inventory`), so the
/// ordinary inventory leaves the owners' ray. Priced as it was, a half-pool
/// entry beside a 300k base vault on a 1M-a-side CPMM pool moved spot +59 bps
/// with a bucket of 10% of a side (+6 bps with 1%; a quarter of that at 4x),
/// and the exit of the same shares moved it +36 bps further. Every share move
/// beside a vault keeps the priced point scaled by the ordinary owners: the
/// price stays, and the premium is unpriced remainder until the depth refill
/// returns it. Without a vault the reserves scale on their own ray and the
/// premium adds depth at once. The exit is also run from the state an entry
/// left when it priced the inventory as it was, with no remainder, which a
/// market can carry until a swap re-hedges its vaults.
#[test]
fn srlp_share_moves_beside_hlp_vaults_keep_the_price_while_a_bucket_is_held() {
    let mut failures = Vec::new();
    for amplification in [1_u64, 4, 50] {
        for (base_hlp, quote_hlp) in [(0_u64, 0_u64), (300_000, 0), (0, 300_000), (300_000, 300_000)] {
            for (asset, share_bps) in [(MarketAsset::Base, 0_u128), (MarketAsset::Base, 100), (MarketAsset::Base, 1_000), (MarketAsset::Quote, 1_000)] {
                let mut m = hlp_pool_6(amplification, base_hlp, quote_hlp);
                let bucket = u64::try_from(m.side(asset).reserves.live_reserve / 10_000 * share_bps).unwrap();
                assert_eq!(m.credit_protected_recenter_reserve(asset, bucket).unwrap(), 0);
                let vaults = base_hlp > 0 || quote_hlp > 0;
                for part in [10_u64, 2] {
                    let label = format!("amp {amplification}, vaults ({base_hlp}, {quote_hlp}), bucket {share_bps} bps of {asset:?}, entry 1/{part} of the pool");
                    let (b, q) = (m.curve_reserve(MarketAsset::Base).unwrap() / part, m.curve_reserve(MarketAsset::Quote).unwrap() / part);
                    let mut shares = 0;
                    let (t, entered, row) = srlp_share_move(&format!("{label}, entry"), &m, SLOT, |t| {
                        shares = t.add_liquidity_with_prefix(b, q)?.srlp_amount;
                        Ok(())
                    })
                    .unwrap_or_else(|| panic!("{label}: entry refused"));
                    failures.extend(row);
                    let (u, exited, row) = srlp_share_move(&format!("{label}, exit"), &t, SLOT, |u| u.remove_liquidity_with_prefix(shares).map(|_| ()))
                        .unwrap_or_else(|| panic!("{label}: exit refused"));
                    failures.extend(row);
                    // Beside a vault the round trip leaves the point where it
                    // was (the two owner scalings floor once each); the
                    // premium stays unpriced.
                    let (p, round_trip) = (view(&m).point, view(&u).point);
                    let slack = point_slack(&m, &view(&m));
                    if vaults
                        && !(round_trip.base_reserve <= p.base_reserve
                            && round_trip.quote_reserve <= p.quote_reserve
                            && p.base_reserve - round_trip.base_reserve <= slack.base_nad
                            && p.quote_reserve - round_trip.quote_reserve <= slack.quote_nad)
                    {
                        failures.push(format!("{label}: the round trip moved the point {p:?} -> {round_trip:?}"));
                    }
                    let mut earlier = String::new();
                    if vaults && m.amm.hlp_funding_base_pricing_offset_nad == 0 && m.amm.hlp_funding_quote_pricing_offset_nad == 0 {
                        let mut d = m.clone();
                        d.add_liquidity_with_prefix(b, q).unwrap();
                        d.amm.hlp_funding_base_pricing_offset_nad = 0;
                        d.amm.hlp_funding_quote_pricing_offset_nad = 0;
                        d.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                        let (_, moved, row) = srlp_share_move(&format!("{label}, exit after an entry that priced the inventory"), &d, SLOT, |d| d.remove_liquidity_with_prefix(shares).map(|_| ()))
                            .unwrap_or_else(|| panic!("{label}: exit after an entry that priced the inventory refused"));
                        failures.extend(row);
                        earlier = format!("; after an entry that priced the inventory, exit {moved:+.4} bps");
                    }
                    println!(
                        "{label}: entry {entered:+.4} bps, exit {exited:+.4} bps{earlier}; unpriced after the entry ({}, {}) nad",
                        t.amm.hlp_funding_base_pricing_offset_nad, t.amm.hlp_funding_quote_pricing_offset_nad
                    );
                }
            }
        }
    }
    assert!(failures.is_empty(), "srLP share moves left their frame:\n{}", failures.join("\n"));
}

/// Random markets (decimals, prices, oracle weights, shapes, hLP vaults,
/// unpriced remainders, loans) holding a recenter bucket of 0.1% to 10% of a
/// side, on one side or both: every srLP entry, from dust to half the pool,
/// and every exit, from 1% to 90% of the ordinary shares, keeps the price
/// and the class-S point (`srlp_share_move`).
#[test]
fn srlp_share_moves_keep_the_price_while_a_bucket_is_held() {
    let mut rng = StdRng::seed_from_u64(seed() ^ 13);
    let mut failures = Vec::new();
    let (mut entries, mut exits, mut beside_vaults, mut worst) = (0, 0, 0, 0.0_f64);
    for case in random_cases(13) {
        let slot = case.slot + 1;
        let mut m = case.m.clone();
        touch(&mut m, slot);
        if m.curve_wiped() || !m.amm.initialized {
            continue;
        }
        let share_bps = [10_u128, 100, 1_000][rng.gen_range(0..3)];
        let sides = rng.gen_range(0..3);
        for (asset, held) in [(MarketAsset::Base, sides != 1), (MarketAsset::Quote, sides != 0)] {
            if held {
                let amount = u64::try_from(m.side(asset).reserves.live_reserve / 10_000 * share_bps).unwrap();
                m.credit_protected_recenter_reserve(asset, amount).unwrap();
            }
        }
        // The instructions' liquidity-change update comes first.
        if m.accrue_interest_to_slot(slot).is_err() || m.update_at_slot(slot).is_err() {
            continue;
        }
        let vaults = !(m.base_hlp_vault.holds_nothing() && m.quote_hlp_vault.holds_nothing());
        let label = format!("{} bucket {share_bps} bps sides {sides}", case.label);
        for divisor in [1_000_000_u64, 1_000, 10, 2] {
            let (b, q) = (m.curve_reserve(MarketAsset::Base).unwrap() / divisor + 2, m.curve_reserve(MarketAsset::Quote).unwrap() / divisor + 2);
            if let Some((_, moved, row)) = srlp_share_move(&format!("{label}: entry 1/{divisor}"), &m, slot, |t| t.add_liquidity(b, q).map(|_| ())) {
                entries += 1;
                beside_vaults += usize::from(vaults);
                worst = worst.max(moved.abs());
                failures.extend(row);
            }
        }
        let ordinary = view(&m).owners.saturating_sub(crate::constants::MIN_LIQUIDITY);
        for percent in [1_u64, 10, 50, 90] {
            let shares = ordinary / 100 * percent;
            if shares == 0 {
                continue;
            }
            if let Some((_, moved, row)) = srlp_share_move(&format!("{label}: exit {percent}%"), &m, slot, |t| t.remove_liquidity(shares).map(|_| ())) {
                exits += 1;
                beside_vaults += usize::from(vaults);
                worst = worst.max(moved.abs());
                failures.extend(row);
            }
        }
    }
    println!("share moves with a held bucket: {entries} entries, {exits} exits, {beside_vaults} beside hLP vaults, largest spot move {worst:.6} bps");
    assert!(failures.is_empty(), "srLP share moves left their frame:\n{}", failures.join("\n"));
    assert!(beside_vaults > 0, "no share move ran beside an hLP vault");
}

/// The junior seed reinvests through the same srLP entry
/// (`compound_junior_seed`), so beside an hLP vault with a held bucket it
/// keeps the price too.
#[test]
fn a_junior_seed_compound_beside_an_hlp_vault_keeps_the_price_while_a_bucket_is_held() {
    let mut failures = Vec::new();
    for amplification in [1_u64, 4] {
        for (base_hlp, quote_hlp) in [(300_000_u64, 0_u64), (0, 300_000)] {
            let mut m = hlp_pool_6(amplification, base_hlp, quote_hlp);
            let bucket = u64::try_from(m.side(MarketAsset::Base).reserves.live_reserve / 10).unwrap();
            assert_eq!(m.credit_protected_recenter_reserve(MarketAsset::Base, bucket).unwrap(), 0);
            // A tenth of each reserve waiting in the seed's swap-fee custody.
            for side in [&mut m.base_side, &mut m.quote_side] {
                let amount = u64::try_from(side.reserves.live_reserve / 10).unwrap();
                side.fees.junior.seed_swap_amount = amount;
                side.fees.swap_fee_liability = amount;
                side.fees.swap_fee_custody_balance = amount;
            }
            let label = format!("amp {amplification}, vaults ({base_hlp}, {quote_hlp}), bucket 10% of base: seed compound");
            let (_, moved, row) = srlp_share_move(&label, &m, SLOT, |t| t.compound_junior_seed().map(|_| ())).unwrap_or_else(|| panic!("{label}: refused"));
            println!("{label}: spot {moved:+.4} bps");
            failures.extend(row);
        }
    }
    assert!(failures.is_empty(), "seed compounds left their frame:\n{}", failures.join("\n"));
}

/// Keeping the point beside a vault refuses no srLP exit: the last ordinary
/// LP leaves, in one exit or in four, while vaults hold srLP, from a fresh
/// pool, beside a held bucket and after a write-off, and each piece keeps the
/// price. An exit the reserve cash cannot pay is refused by the cash gate
/// before any state is written, as every exit is.
#[test]
fn the_last_ordinary_srlp_exit_beside_hlp_vaults_is_never_refused() {
    let mut failures = Vec::new();
    let (mut ran, mut cash_gated) = (0, 0);
    for amplification in [1_u64, 4, 50] {
        for (base_hlp, quote_hlp) in [(300_000_u64, 0_u64), (0, 300_000), (300_000, 300_000)] {
            let pool = hlp_pool_6(amplification, base_hlp, quote_hlp);
            let mut states = vec![("fresh".to_string(), pool.clone())];
            let mut held = pool.clone();
            let bucket = u64::try_from(held.side(MarketAsset::Quote).reserves.live_reserve / 10).unwrap();
            held.credit_protected_recenter_reserve(MarketAsset::Quote, bucket).unwrap();
            states.push(("10% quote bucket".to_string(), held));
            for debt_asset in [MarketAsset::Quote, MarketAsset::Base] {
                let debt = pool.side(debt_asset).reserves.cash_reserve * 2 / 5;
                let mut t = pool.clone();
                let Some(mut position) = try_seed_position(&mut t, debt_asset, debt, debt * 95 / 100) else { continue };
                next_slot_principal(&mut t);
                t.refresh_risk_at_slot(SLOT).unwrap();
                if emergency_at(&mut t, &mut position, debt_asset, SLOT).is_ok() {
                    states.push((format!("write-off of a {debt_asset:?} debt"), t));
                }
            }
            for (state, m) in states {
                let ordinary = view(&m).owners - crate::constants::MIN_LIQUIDITY - m.tranches.junior_reserve_shares - m.base_side.shares.forfeited_srlp_supply;
                for pieces in [1_u64, 4] {
                    let label = format!("amp {amplification}, vaults ({base_hlp}, {quote_hlp}), {state}, last ordinary exit in {pieces}");
                    ran += 1;
                    let mut t = m.clone();
                    for i in 0..pieces {
                        let shares = if i + 1 == pieces { ordinary - ordinary / pieces * (pieces - 1) } else { ordinary / pieces };
                        let payout = |asset: MarketAsset| t.side(asset).shares.reserve_for_burn(t.curve_reserve(asset).unwrap(), shares).unwrap();
                        if payout(MarketAsset::Base) > t.base_side.reserves.cash_reserve || payout(MarketAsset::Quote) > t.quote_side.reserves.cash_reserve {
                            cash_gated += 1;
                            break;
                        }
                        match srlp_share_move(&format!("{label}, piece {i}"), &t, SLOT, |u| u.remove_liquidity(shares).map(|_| ())) {
                            Some((next, _, row)) => {
                                failures.extend(row);
                                t = next;
                            }
                            None => {
                                failures.push(format!("{label}: piece {i} refused"));
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    println!("last ordinary exits beside vaults: {ran} runs, {cash_gated} stopped by the cash gate");
    assert!(failures.is_empty(), "last ordinary exits failed:\n{}", failures.join("\n"));
}


// ---------------------------------------------------------------------------
// Share moves and hLP exits beside a vault the last swap did not rebuild
// ---------------------------------------------------------------------------

/// Markets whose vaults hold more or less of their borrowed token than they
/// owe until the next swap rebuilds them (`Market::ordinary_book`): a terminal
/// close beside a surviving vault, an external flash close or no-swap
/// write-off, an srLP entry beside a held bucket, its release, a partial flash
/// rescue, and a vault frozen beside one holding such a residual. No funding
/// is owed in any of them.
pub(super) fn stale_hedge_markets(amplification: u64, lambda: u16) -> Vec<(String, Market)> {
    let mut out = Vec::new();
    let guided = |mut m: Market| {
        if lambda > 0 {
            guide(&mut m, lambda);
        }
        m
    };
    let close = |mut m: Market, target: MarketAsset| -> Option<Market> {
        let start = m.operation_start_mark_e18().ok()?;
        let plan = m.prepare_terminal_hlp_waterfall(target, SLOT, 0, 0).ok()?;
        plan.consume(&mut m, u64::MAX).ok()?;
        let point = m.pricing_point_before_loss().ok()?;
        m.book_protocol_interest(ProtocolAuctionSplit::default()).ok()?;
        m.finalize_amm_socialized_loss_and_observe_risk(SLOT, point).ok()?;
        m.cap_risk_at_operation_start(start).ok()?;
        Some(m)
    };
    let freeze = |mut m: Market, target: MarketAsset| -> Option<Market> {
        lift_funding(&mut m, target, 20_000)?;
        m.prepare_amm_for_swap(SLOT).ok()?;
        m.freeze_negative_hlp_vaults().ok()?;
        if !m.hlp_frozen(target) {
            return None;
        }
        let _ = m.finalize_amm_transition_and_observe_risk(SLOT);
        Some(m)
    };
    let bucket_entry = |mut m: Market, asset: MarketAsset| -> Option<Market> {
        let bucket = u64::try_from(m.side(asset).reserves.live_reserve / 10).ok()?;
        m.credit_protected_recenter_reserve(asset, bucket).ok()?;
        let (b, q) = (m.curve_reserve(MarketAsset::Base).ok()? / 2, m.curve_reserve(MarketAsset::Quote).ok()? / 2);
        m.add_liquidity(b, q).ok()?;
        m.finalize_amm_transition_and_observe_risk(SLOT).ok()?;
        Some(m)
    };
    for target in [MarketAsset::Base, MarketAsset::Quote] {
        let pool = guided(hlp_pool_6(amplification, 300_000, 300_000));
        if let Some(m) = freeze(pool.clone(), target).and_then(|m| close(m, target)) {
            out.push((format!("terminal close of the {target:?} vault"), m));
        }
        if let Some(m) = bucket_entry(pool.clone(), target.opposite()).and_then(|m| freeze(m, target)) {
            out.push((format!("{target:?} vault frozen beside a bucket entry"), m));
        }
    }
    for (base_hlp, quote_hlp) in [(300_000_u64, 300_000_u64), (300_000, 0), (0, 300_000)] {
        let pool = guided(hlp_pool_6(amplification, base_hlp, quote_hlp));
        for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
            for flash in [true, false] {
                let mut t = pool.clone();
                let debt = pool.side(debt_asset).reserves.cash_reserve / 100 * 40;
                let Some(mut position) = try_seed_position(&mut t, debt_asset, debt, debt * 95 / 100) else { continue };
                next_slot_principal(&mut t);
                if t.refresh_risk_at_slot(SLOT).is_err() {
                    continue;
                }
                let closed = if flash {
                    flash_external_at(&mut t, &mut position, debt_asset, SLOT).is_ok() && t.finalize_amm_transition_and_observe_risk(SLOT).is_ok()
                } else {
                    emergency_at(&mut t, &mut position, debt_asset, SLOT).is_ok()
                };
                if !closed {
                    continue;
                }
                let kind = if flash { "flash close" } else { "write-off" };
                out.push((format!("vaults ({base_hlp},{quote_hlp}) {kind} of a {debt_asset:?} debt"), t.clone()));
                for asset in [MarketAsset::Base, MarketAsset::Quote] {
                    if let Some(m) = bucket_entry(t.clone(), asset) {
                        out.push((format!("vaults ({base_hlp},{quote_hlp}) {kind} of a {debt_asset:?} debt, {asset:?} bucket entry"), m));
                    }
                }
            }
        }
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let Some(m) = bucket_entry(pool.clone(), asset) else { continue };
            out.push((format!("vaults ({base_hlp},{quote_hlp}) {asset:?} bucket entry"), m.clone()));
            let mut r = m.clone();
            if r.release_protected_recenter_reserves().is_ok() && r.finalize_amm_transition_and_observe_risk(SLOT).is_ok() {
                out.push((format!("vaults ({base_hlp},{quote_hlp}) {asset:?} bucket entry and release"), r));
            }
        }
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let mut p = pool.clone();
            if vault(&p, target).debt_shares == 0 || lift_funding(&mut p, target, 150).is_none() || p.update_at_slot(SLOT).is_err() {
                continue;
            }
            if let Ok((quote, resumed)) = p.price_hlp_flash_recovery(target, fee(), fee()) {
                if !quote.full && p.begin_hlp_flash_recovery(quote).is_ok() && p.settle_hlp_flash_recovery(quote, resumed, SLOT).is_ok() {
                    // The partial rescue paid the funding the lift added.
                    out.push((format!("vaults ({base_hlp},{quote_hlp}) partial rescue of the {target:?} vault"), p));
                }
            }
        }
    }
    out
}

fn ordinary_srlp(m: &Market) -> u64 {
    view(m).owners - crate::constants::MIN_LIQUIDITY - m.tranches.junior_reserve_shares - m.base_side.shares.forfeited_srlp_supply
}

fn dust_swaps_pass(m: &Market) -> bool {
    [MarketAsset::Base, MarketAsset::Quote].into_iter().all(|asset_in| {
        let amount = (m.curve_reserve(asset_in).unwrap() / 1_000_000).max(10);
        settle_swap(m, SLOT, asset_in, amount, false).is_some()
    })
}

fn srlp_exit(m: &Market, shares: u64) -> Result<(Market, (u64, u64))> {
    let mut t = m.clone();
    let receipt = t.remove_liquidity(shares)?;
    t.finalize_amm_transition_and_observe_risk(SLOT)?;
    t.assert_market_invariants()?;
    Ok((t, (receipt.base_amount_out, receipt.quote_amount_out)))
}

/// An srLP exit as its handler runs it given the hLP prefix: a pending vault
/// residual settles first (and after, if the exit left one).
fn srlp_exit_with_prefix(m: &Market, shares: u64) -> Result<(Market, (u64, u64))> {
    let mut t = m.clone();
    let receipt = t.remove_liquidity_with_prefix(shares)?;
    t.finalize_amm_transition_and_observe_risk(SLOT)?;
    t.assert_market_invariants()?;
    Ok((t, (receipt.base_amount_out, receipt.quote_amount_out)))
}

/// The market an srLP move given the hLP prefix starts from: its rebuild of a
/// pending vault residual applied, if one was needed.
fn rebuilt_for_share_move(m: &Market) -> (Market, bool) {
    let mut r = m.clone();
    let rebuilt = r.rebuild_for_share_move(true).unwrap().is_some();
    (r, rebuilt)
}

fn refused_for_the_prefix<T>(result: &Result<T>) -> bool {
    matches!(result, Err(e) if format!("{e:?}").contains("HlpRebuildAccountsRequired"))
}

/// An hLP exit as its handler runs it, with both vaults' srLP accounts
/// (`settle_first`: funding settled first) or without.
fn hlp_exit(m: &Market, target: MarketAsset, receipts: u64, settle_first: bool) -> Result<(Market, u64)> {
    let mut t = m.clone();
    if settle_first && !t.curve_wiped() && !t.hlp_terminally_closed(target) {
        t.settle_hlp_funding()?;
    }
    t.checkpoint_hlp_yield_from_srlp(target)?;
    let receipt = t.withdraw_single_sided(target, receipts)?;
    t.book_protocol_interest(ProtocolAuctionSplit::default())?;
    if !t.hlp_terminally_closed(target) {
        t.finalize_amm_transition_and_observe_risk(SLOT)?;
    }
    t.assert_market_invariants()?;
    // The target leg alone omits the exiting holder's signed payment.
    let other = receipt.opposite_amount_out;
    let value = if other == 0 { 0 } else {
        let mark = m.current_concentrated_spot_price_e18()?.unwrap();
        m.spot_convert(target.opposite(), other.unsigned_abs() as u64, mark,
            if other < 0 { crate::math::Rounding::Up } else { crate::math::Rounding::Down })?
    };
    let net = i128::from(receipt.target_amount_out) + other.signum() * i128::from(value);
    Ok((t, net.try_into().unwrap()))
}

/// Beside a vault holding a residual (the part of the reserves the next swap's
/// rebuild owes it, at the mark) an srLP exit without the hLP prefix is
/// refused, and one with it settles the residual first, as a swap would, and
/// is then paid pro rata. Ordinary exits of up to 99.9% that way never leave
/// swaps or hLP exits refused, and the rest of the ordinary srLP leaves at
/// once. Paid pro rata of the stale reserves, an exit took that part and the
/// rebuild could not settle any more: from a terminal close and 87.5% exits,
/// or a write-off, a bucket entry and 98% exits, every swap and the remaining
/// exit were refused.
#[test]
fn share_moves_beside_a_stale_hedge_never_strand_the_market() {
    let (mut exits, mut rebuilt_first, mut refused_without) = (0, 0, 0);
    let (mut worst_spot_ppm, mut worst_depth_ppm) = (0.0_f64, 0.0_f64);
    let mut failures = Vec::new();
    for amplification in [1_u64, 4, 50] {
        for (state, m) in stale_hedge_markets(amplification, 0) {
            if m.amm.frozen_hlp_mask != 0 {
                continue;
            }
            let ordinary = ordinary_srlp(&m);
            let (r, rebuilt) = rebuilt_for_share_move(&m);
            let spot = |x: &Market| x.current_concentrated_spot_price_e18().unwrap().unwrap() as f64;
            worst_spot_ppm = worst_spot_ppm.max((spot(&r) / spot(&m) - 1.0).abs() * 1e6);
            for per_mille in [500_u64, 875, 940, 980, 990, 999] {
                let label = format!("amp {amplification}, {state}, {per_mille}/1000 of ordinary srLP leaves");
                let shares = ordinary / 1000 * per_mille;
                // Without the prefix: refused exactly while a rebuild is needed.
                let plain = srlp_exit(&m, shares);
                if rebuilt != refused_for_the_prefix(&plain) {
                    failures.push(format!("{label}: rebuild needed {rebuilt}, exit without the prefix {:?}", plain.as_ref().err()));
                }
                refused_without += usize::from(refused_for_the_prefix(&plain));
                rebuilt_first += usize::from(rebuilt);
                let t = match srlp_exit_with_prefix(&m, shares) {
                    Ok((t, _)) => t,
                    Err(e) => {
                        failures.push(format!("{label}: exit with the prefix {e:?}"));
                        continue;
                    }
                };
                exits += 1;
                // The rebuild keeps the price; the exit then keeps it with the
                // point the owners' share of it, down its ray only as far as
                // the inventory left requires.
                let (before, after) = (view(&r), view(&t));
                let (b, a) = (before.spot.unwrap().base_e18 as f64, after.spot.unwrap().base_e18 as f64);
                worst_spot_ppm = worst_spot_ppm.max((a / b - 1.0).abs() * 1e6);
                let scale = |value: u128| crate::math::mul_div_u128(value, u128::from(after.owners), u128::from(before.owners)).unwrap();
                let expected = ConcentratedCurvePoint { base_reserve: scale(before.point.base_reserve), quote_reserve: scale(before.point.quote_reserve) };
                let fitted = expected.within_inventory(after.inventory).unwrap_or_default();
                let slack = point_slack(&r, &before);
                if after.point.base_reserve + slack.base_nad < fitted.base_reserve || after.point.quote_reserve + slack.quote_nad < fitted.quote_reserve || !on_ray(&expected, &after.point, slack) {
                    failures.push(format!("{label}: point {:?}, owner-scaled {expected:?} fitted to the inventory {fitted:?}", after.point));
                }
                worst_depth_ppm = worst_depth_ppm.max((1.0 - after.point.base_reserve as f64 / expected.base_reserve as f64) * 1e6);
                if !dust_swaps_pass(&t) {
                    failures.push(format!("{label}: swaps refused"));
                }
                for target in [MarketAsset::Base, MarketAsset::Quote] {
                    let receipts = vault(&t, target).hlp_supply / 2;
                    if receipts == 0 || t.hlp_terminally_closed(target) {
                        continue;
                    }
                    for settle_first in [false, true] {
                        if let Err(e) = hlp_exit(&t, target, receipts, settle_first) {
                            failures.push(format!("{label}: half the {target:?} vault's exit (settle first {settle_first}) {e:?}"));
                        }
                    }
                }
                // The remaining ordinary srLP leaves at once.
                let rest = ordinary_srlp(&t);
                if rest > 0 {
                    if let Err(e) = srlp_exit_with_prefix(&t, rest) {
                        failures.push(format!("{label}: the remaining ordinary exit {e:?}"));
                    }
                }
            }
        }
    }
    println!("stale-hedge exits: {exits} ran with the prefix ({rebuilt_first} rebuilt first), {refused_without} refused without it; spot moved at most {worst_spot_ppm:.4} ppm; point at most {worst_depth_ppm:.1} ppm below the owners' share");
    assert!(worst_spot_ppm < 0.01, "spot moved {worst_spot_ppm} ppm");
    assert!(exits >= 800 && rebuilt_first >= 300, "only {exits} exits ran, {rebuilt_first} rebuilt first");
    assert!(failures.is_empty(), "exits stranded the market:\n{}", failures.join("\n"));
}

/// After an external flash close beside both vaults, the whole remaining
/// ordinary srLP leaves without waiting for a swap, given the hLP prefix (and
/// is refused without it). Paid pro rata of the stale reserves it took the
/// part the vaults' rebuild owed them, and was refused.
#[test]
fn the_last_ordinary_exit_after_an_external_flash_close_passes() {
    let mut ran = 0;
    for amplification in [1_u64, 4, 50] {
        for debt_asset in [MarketAsset::Quote, MarketAsset::Base] {
            let mut t = hlp_pool_6(amplification, 300_000, 300_000);
            let debt = t.side(debt_asset).reserves.cash_reserve * 2 / 5;
            let Some(mut position) = try_seed_position(&mut t, debt_asset, debt, debt * 95 / 100) else { continue };
            next_slot_principal(&mut t);
            t.refresh_risk_at_slot(SLOT).unwrap();
            flash_external_at(&mut t, &mut position, debt_asset, SLOT).unwrap();
            t.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
            assert!(t.base_hlp_vault.write_off_recovery_exempt > 0 || t.quote_hlp_vault.write_off_recovery_exempt > 0);
            assert!(refused_for_the_prefix(&srlp_exit(&t, ordinary_srlp(&t))), "amp {amplification}, {debt_asset:?} debt: last exit without the prefix");
            let (after, _) = srlp_exit_with_prefix(&t, ordinary_srlp(&t)).unwrap_or_else(|e| panic!("amp {amplification}, {debt_asset:?} debt: last exit {e:?}"));
            assert!(dust_swaps_pass(&after), "amp {amplification}, {debt_asset:?} debt: swaps refused after the last exit");
            ran += 1;
        }
    }
    assert_eq!(ran, 6);
}

/// An srLP exit or entry beside vaults, given the hLP prefix, is paid or
/// charged what it would be right after a dust swap, which rebuilds the
/// vaults at the mark: the same tokens, within the dust swap's own effect. Its value at the mark is what a pro-rata share of the reserves is
/// worth there. Entries are compared without a held bucket: a swap re-anchors
/// a held bucket's pricing.
#[test]
fn srlp_moves_beside_vaults_pay_what_a_dust_swap_first_pays() {
    let (mut exits, mut entries, mut worst_exit, mut worst_entry) = (0, 0, 0.0_f64, 0.0_f64);
    let mut failures = Vec::new();
    for amplification in [1_u64, 4, 50] {
        for lambda in [0_u16, 5_000] {
            for (state, m) in stale_hedge_markets(amplification, lambda) {
                let label = format!("amp {amplification}, lambda {lambda}, {state}");
                let dust = (m.curve_reserve(MarketAsset::Base).unwrap() / 100_000_000).max(10);
                let Some((d, _)) = settle_swap(&m, SLOT, MarketAsset::Base, dust, false) else { continue };
                let ppm = |a: u64, b: u64| (a as f64 - b as f64).abs() / b.max(1) as f64 * 1e6;
                let n = ordinary_srlp(&m) / 10;
                let mut exit = |x: &Market| x.clone().remove_liquidity_with_prefix(n).map(|r| (r.base_amount_out, r.quote_amount_out));
                if let (Ok(now), Ok(after)) = (exit(&m), exit(&d)) {
                    exits += 1;
                    let off = ppm(now.0, after.0).max(ppm(now.1, after.1));
                    worst_exit = worst_exit.max(off);
                    if off > 1.0 {
                        failures.push(format!("{label}: exit {now:?} vs after a dust swap {after:?}"));
                    }
                    let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
                    let value = |b: u64, q: u64| {
                        Price::value_at(m.normalize_amount(u128::from(b), m.base_side.asset_decimals).unwrap(), spot, Rounding::Down).unwrap()
                            + m.normalize_amount(u128::from(q), m.quote_side.asset_decimals).unwrap()
                    };
                    let pro_rata = (
                        m.base_side.shares.reserve_for_burn(m.curve_reserve(MarketAsset::Base).unwrap(), n).unwrap(),
                        m.quote_side.shares.reserve_for_burn(m.curve_reserve(MarketAsset::Quote).unwrap(), n).unwrap(),
                    );
                    let atoms = 2 * (atom_nad(&m, MarketAsset::Base) + atom_nad(&m, MarketAsset::Quote));
                    if value(now.0, now.1).abs_diff(value(pro_rata.0, pro_rata.1)) > atoms + value(pro_rata.0, pro_rata.1) / 10_000_000_000 {
                        failures.push(format!("{label}: exit {now:?} worth other than the pro-rata {pro_rata:?} at the mark"));
                    }
                }
                let held = m.base_side.reserves.protected_recenter_reserve > 0 || m.quote_side.reserves.protected_recenter_reserve > 0;
                if m.amm.frozen_hlp_mask != 0 || held {
                    continue;
                }
                let (b, q) = (m.curve_reserve(MarketAsset::Base).unwrap() / 10, m.curve_reserve(MarketAsset::Quote).unwrap() / 10);
                let entry = |x: &Market| x.clone().add_liquidity_with_prefix(b, q).map(|r| (r.base_reserve_credit as f64 / r.srlp_amount as f64, r.quote_reserve_credit as f64 / r.srlp_amount as f64));
                if let (Ok(now), Ok(after)) = (entry(&m), entry(&d)) {
                    entries += 1;
                    let off = ((now.0 / after.0 - 1.0).abs()).max((now.1 / after.1 - 1.0).abs()) * 1e6;
                    worst_entry = worst_entry.max(off);
                    if off > 1.0 {
                        failures.push(format!("{label}: entry credits per share {now:?} vs after a dust swap {after:?}"));
                    }
                }
            }
        }
    }
    println!("{exits} exits, {entries} entries; worst vs a dust swap first: exit {worst_exit:.4} ppm, entry {worst_entry:.4} ppm");
    assert!(exits >= 100 && entries >= 50, "{exits} exits, {entries} entries");
    assert!(failures.is_empty(), "moves priced off the rebuilt book:\n{}", failures.join("\n"));
}

/// An hLP exit beside a vault holding a residual is paid what it would be right
/// after a dust swap, with or without both vaults' accounts: it settles its
/// part of the residual at the mark, with no price impact. Sold on the curve,
/// half of the vault surviving a terminal close was underpaid 195 bps.
#[test]
fn hlp_exits_beside_a_stale_hedge_pay_what_a_dust_swap_first_pays() {
    let (mut ran, mut worst) = (0, f64::MIN);
    let mut failures = Vec::new();
    for amplification in [1_u64, 4, 50] {
        for lambda in [0_u16, 5_000] {
            for (state, m) in stale_hedge_markets(amplification, lambda) {
                for target in [MarketAsset::Base, MarketAsset::Quote] {
                    let receipts = vault(&m, target).hlp_supply / 2;
                    if receipts == 0 || m.hlp_frozen(target) || m.hlp_terminally_closed(target) {
                        continue;
                    }
                    let dust = (m.curve_reserve(MarketAsset::Base).unwrap() / 10_000_000).max(10);
                    let Some((d, _)) = settle_swap(&m, SLOT, MarketAsset::Base, dust, false) else { continue };
                    let Ok((_, after)) = hlp_exit(&d, target, receipts, true) else { continue };
                    for settle_first in [false, true] {
                        let label = format!("amp {amplification}, lambda {lambda}, {state}: half the {target:?} vault (settle first {settle_first})");
                        match hlp_exit(&m, target, receipts, settle_first) {
                            Ok((_, now)) => {
                                ran += 1;
                                let under = (after as f64 / now as f64 - 1.0) * 1e4;
                                worst = worst.max(under);
                                if under > 0.001 {
                                    failures.push(format!("{label}: paid {now}, {after} after a dust swap ({under:+.4} bps)"));
                                }
                            }
                            Err(e) => failures.push(format!("{label}: refused {e:?}")),
                        }
                    }
                }
            }
        }
    }
    println!("{ran} hLP exits; worst underpayment against a dust swap first {worst:+.6} bps");
    assert!(ran >= 200, "only {ran} exits");
    assert!(failures.is_empty(), "hLP exits underpaid:\n{}", failures.join("\n"));
}

/// An srLP entry and the exit of the shares it got, beside vaults holding a
/// residual, never return more of either token than went in. Priced off the
/// reserves, the entry bought a share of them while the exit is paid its share
/// of the book, and the round trip swapped one token for the other at the
/// mark, with no fee.
#[test]
fn srlp_round_trips_beside_vaults_never_return_more_of_either_token() {
    let (mut ran, mut worst) = (0, i128::MIN);
    let mut failures = Vec::new();
    for amplification in [1_u64, 4, 50] {
        for lambda in [0_u16, 5_000] {
            for (state, m) in stale_hedge_markets(amplification, lambda) {
                if m.amm.frozen_hlp_mask != 0 {
                    continue;
                }
                for divisor in [1_000_000_u64, 1_000, 10, 2] {
                    let (b, q) = (m.curve_reserve(MarketAsset::Base).unwrap() / divisor + 1, m.curve_reserve(MarketAsset::Quote).unwrap() / divisor + 1);
                    let mut t = m.clone();
                    let entry = t.add_liquidity_with_prefix(b, q).unwrap_or_else(|e| panic!("{state}: entry {e:?}"));
                    t.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                    let exit = t.remove_liquidity_with_prefix(entry.srlp_amount).unwrap_or_else(|e| panic!("{state}: exit {e:?}"));
                    ran += 1;
                    let gain = (exit.base_amount_out as i128 - entry.base_reserve_credit as i128).max(exit.quote_amount_out as i128 - entry.quote_reserve_credit as i128);
                    worst = worst.max(gain);
                    if gain > 0 {
                        failures.push(format!(
                            "amp {amplification}, lambda {lambda}, {state}, 1/{divisor} of the pool: in ({}, {}) out ({}, {})",
                            entry.base_reserve_credit, entry.quote_reserve_credit, exit.base_amount_out, exit.quote_amount_out
                        ));
                    }
                }
            }
        }
    }
    println!("{ran} round trips; most of a token back beyond its input {worst} atoms");
    assert!(ran >= 500, "only {ran} round trips");
    assert!(failures.is_empty(), "round trips returned more:\n{}", failures.join("\n"));
}


/// Funding a vault owes stays with it until a rebuild pays it, as the pricing
/// inventory keeps it, so ordinary exits beside unpaid funding are paid as
/// before: the last one leaves, and each keeps the priced point owner-scaled.
/// Priced off the indexed debt instead, exits took the funding's value in the
/// vault's target token from an inventory that did not hold it: the last
/// exit was refused and large ones cut depth below the owners' share.
#[test]
fn ordinary_exits_beside_unpaid_funding_pass_and_keep_their_depth() {
    let mut failures = Vec::new();
    let mut ran = 0;
    for amplification in [1_u64, 4, 50] {
        for (base_hlp, quote_hlp) in [(300_000_u64, 0_u64), (0, 300_000), (300_000, 30_000)] {
            for later in [SLOT + 5_000, SLOT + 216_000] {
                let mut m = hlp_pool_6(amplification, base_hlp, quote_hlp);
                m.accrue_interest_to_slot(later).unwrap();
                m.update_at_slot(later).unwrap();
                assert!(m.hlp_funding_accrued().unwrap());
                let ordinary = ordinary_srlp(&m);
                let before = view(&m);
                for per_mille in [900_u64, 990, 999, 1000] {
                    let label = format!("amp {amplification}, vaults ({base_hlp},{quote_hlp}), +{} slots, {per_mille}/1000 leaves", later - SLOT);
                    let shares = if per_mille == 1000 { ordinary } else { ordinary / 1000 * per_mille };
                    let mut t = m.clone();
                    if let Err(e) = t.remove_liquidity(shares).and_then(|_| t.finalize_amm_transition_and_observe_risk(later)) {
                        failures.push(format!("{label}: refused {e:?}"));
                        continue;
                    }
                    ran += 1;
                    if per_mille == 1000 {
                        continue;
                    }
                    let after = view(&t);
                    let allow = point_slack(&m, &before);
                    let scale = |value: u128| crate::math::mul_div_u128(value, u128::from(after.owners), u128::from(before.owners)).unwrap();
                    let (db, dq) = (scale(before.point.base_reserve).abs_diff(after.point.base_reserve), scale(before.point.quote_reserve).abs_diff(after.point.quote_reserve));
                    if db > allow.base_nad || dq > allow.quote_nad {
                        failures.push(format!("{label}: point {:?} is not the owner-scaled one (off by {db}, {dq})", after.point));
                    }
                }
            }
        }
    }
    assert!(ran >= 60, "only {ran} exits ran");
    assert!(failures.is_empty(), "exits beside unpaid funding:\n{}", failures.join("\n"));
}

// Residual settlement beside hLP vaults. A vault's srLP claim on its borrowed
// asset follows the reserves while its recorded leg does not, so after a
// write-off, a close, a bucket entry or a release a vault holds a residual
// until a rebuild settles it at the mark. srLP moves never price that residual
// at a mark the mover picks: without the hLP prefix they are refused while one
// is pending, and with it they rebuild first.

fn residual_value(m: &Market, price: u128, base_atoms: i128, quote_atoms: i128) -> f64 {
    base_atoms as f64 * atom_nad(m, MarketAsset::Base) as f64 * price as f64 / PRICE_SCALE as f64 + quote_atoms as f64 * atom_nad(m, MarketAsset::Quote) as f64
}

fn residual_spot(m: &Market) -> u128 {
    m.current_concentrated_spot_price_e18().unwrap().unwrap()
}

/// A fresh authenticated report bound by the next instruction, as `bind_oracle`
/// applies it (point, center and shape kept, guided mark moved by
/// `(O'/O)^λ`), then that instruction's liquidity update.
fn guided_report(m: &Market, num: u128, den: u128, slot: u64) -> Option<Market> {
    let mut t = m.clone();
    let o = t.oracle.runtime.observation().ok()?;
    let observation = OracleObservation { price_e18: o.price_e18 * num / den, ..o };
    t.oracle.runtime = RuntimePricing::bind(t.oracle.policy, observation);
    t.oracle.last_observation = observation;
    t.curve_revision += 1;
    t.accrue_interest_to_slot(slot).ok()?;
    let _ = t.prepare_amm_for_swap(slot);
    let _ = t.advance_one_amm_controller_target(slot);
    t.update_at_slot(slot).ok()?;
    Some(t)
}

/// An srLP round trip across a mark move (a guided report the caller binds in
/// its next instruction) never gains, whatever mix of prefixed and unprefixed
/// legs the caller picks. Priced against the book at each leg's mark, an entry
/// paid for its slice of the residual's settlement at one mark and the exit
/// was paid it at the next: +1.91 bps of the pool for a 1x-pool round trip
/// across a 100 bps report after a terminal close, +3.56 for 10x. Unprefixed
/// moves are refused exactly while a rebuild is pending.
#[test]
fn srlp_round_trips_across_a_report_never_gain() {
    let mut states = Vec::new();
    for amplification in [1_u64, 4, 50] {
        states.extend(stale_hedge_markets(amplification, 5_000).into_iter().map(|(s, m)| (format!("amp {amplification}, {s}"), m)));
        for (base_hlp, quote_hlp) in [(300_000_u64, 300_000_u64), (300_000, 0), (0, 300_000)] {
            for asset in [MarketAsset::Base, MarketAsset::Quote] {
                let mut m = hlp_pool_6(amplification, base_hlp, quote_hlp);
                guide(&mut m, 5_000);
                let bucket = u64::try_from(m.side(asset).reserves.live_reserve / 10).unwrap();
                if m.credit_protected_recenter_reserve(asset, bucket).is_ok() && m.finalize_amm_transition_and_observe_risk(SLOT).is_ok() {
                    states.push((format!("amp {amplification}, vaults ({base_hlp},{quote_hlp}), {asset:?} bucket held"), m));
                }
            }
        }
    }
    let (mut ran, mut refused, mut worst) = (0, 0, f64::MIN);
    let mut failures = Vec::new();
    for (state, m) in states {
        if m.amm.frozen_hlp_mask != 0 || m.ordinary_book().unwrap().is_none() {
            continue;
        }
        let pool = {
            let r = m.curve_reserves_nad().unwrap();
            r.base as f64 * residual_spot(&m) as f64 / PRICE_SCALE as f64 + r.quote as f64
        };
        let pending = m.share_move_needs_rebuild().unwrap();
        for mult in [1_u64, 10] {
            let (b, q) = (m.curve_reserve(MarketAsset::Base).unwrap() * mult, m.curve_reserve(MarketAsset::Quote).unwrap() * mult);
            if pending {
                if !refused_for_the_prefix(&m.clone().add_liquidity(b, q)) || !refused_for_the_prefix(&m.clone().remove_liquidity(ordinary_srlp(&m) / 10)) {
                    failures.push(format!("{state}: an unprefixed move passed beside a pending residual"));
                }
                refused += 1;
            }
            for move_bps in [-200_i128, -50, 50, 200] {
                for (entry_prefix, exit_prefix) in [(true, true), (true, false), (false, true), (false, false)] {
                    let mut t = m.clone();
                    let entered = if entry_prefix { t.add_liquidity_with_prefix(b, q) } else { t.add_liquidity(b, q) };
                    let Ok(entry) = entered else { continue };
                    t.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                    let Some(mut u) = guided_report(&t, (10_000 + move_bps) as u128, 10_000, SLOT) else { continue };
                    let p1 = residual_spot(&u);
                    let exited = if exit_prefix { u.remove_liquidity_with_prefix(entry.srlp_amount) } else { u.remove_liquidity(entry.srlp_amount) };
                    let Ok(exit) = exited else { continue };
                    ran += 1;
                    let gain = residual_value(&m, p1, i128::from(exit.base_amount_out) - i128::from(entry.base_reserve_credit), i128::from(exit.quote_amount_out) - i128::from(entry.quote_reserve_credit));
                    worst = worst.max(gain / pool * 1e4);
                    // Two atoms of each token cover the rounding of both legs.
                    if gain > residual_value(&m, p1, 2, 2) {
                        failures.push(format!("{state}, entry {mult}x (prefix {entry_prefix}), report {move_bps:+} bps, exit (prefix {exit_prefix}): gained {:.6} bps of the pool", gain / pool * 1e4));
                    }
                }
            }
        }
    }
    println!("{ran} round trips across a report; {refused} unprefixed entries and exits refused beside a pending residual; best {worst:+.6} bps of the pool");
    assert!(ran >= 1_000 && refused >= 100, "{ran} round trips, {refused} refusals");
    assert!(failures.is_empty(), "round trips gained:\n{}", failures.join("\n"));
}

/// After an external write-off or flash close, the gap it opened is exempt
/// from the swap recovery bonus. An srLP entry (with the prefix it settles the
/// residual first; without it it is refused) never grows that gap, so the next
/// swap supplying the vault's borrowed asset pays no bonus from the vault.
/// Priced against the book, an entry grew the gap 15% (1x the pool) to 27%
/// (10x) past the exemption, and the next swap was paid up to 0.065 bps of the
/// pool from the vault.
#[test]
fn an_entry_beside_a_write_off_gap_earns_the_next_swap_no_recovery_bonus() {
    let (mut ran, mut failures) = (0, Vec::new());
    for amplification in [1_u64, 4, 50] {
        for lambda in [0_u16, 5_000] {
            for (base_hlp, quote_hlp) in [(300_000_u64, 300_000_u64), (300_000, 0), (0, 300_000)] {
                let mut pool = hlp_pool_6(amplification, base_hlp, quote_hlp);
                if lambda > 0 {
                    guide(&mut pool, lambda);
                }
                for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
                    for flash in [true, false] {
                        let mut t = pool.clone();
                        let debt = pool.side(debt_asset).reserves.cash_reserve / 100 * 40;
                        let Some(mut position) = try_seed_position(&mut t, debt_asset, debt, debt * 95 / 100) else { continue };
                        next_slot_principal(&mut t);
                        if t.refresh_risk_at_slot(SLOT).is_err() {
                            continue;
                        }
                        let closed = if flash {
                            flash_external_at(&mut t, &mut position, debt_asset, SLOT).is_ok() && t.finalize_amm_transition_and_observe_risk(SLOT).is_ok()
                        } else {
                            emergency_at(&mut t, &mut position, debt_asset, SLOT).is_ok()
                        };
                        if !closed || (t.base_hlp_vault.write_off_recovery_exempt == 0 && t.quote_hlp_vault.write_off_recovery_exempt == 0) {
                            continue;
                        }
                        for target in [MarketAsset::Base, MarketAsset::Quote] {
                            let v = vault(&t, target);
                            if v.srlp_shares == 0 || v.write_off_recovery_exempt == 0 {
                                continue;
                            }
                            let borrowed = target.opposite();
                            let size = (crate::transitions::liquidity::hlp_recovery_gaps(&t).unwrap()[target.code() as usize] * 4).max(t.curve_reserve(borrowed).unwrap() / 100);
                            let bonus = |x: &Market| settle_swap(x, SLOT, borrowed, size, false).map(|(_, q)| q.recovery.bonus_output).unwrap_or(0);
                            let before = bonus(&t);
                            for mult in [1_u64, 10] {
                                let (b, q) = (t.curve_reserve(MarketAsset::Base).unwrap() * mult, t.curve_reserve(MarketAsset::Quote).unwrap() * mult);
                                if t.share_move_needs_rebuild().unwrap() && !refused_for_the_prefix(&t.clone().add_liquidity(b, q)) {
                                    failures.push(format!("amp {amplification}, lambda {lambda}, {target:?} vault: an unprefixed entry passed beside the gap"));
                                }
                                let mut u = t.clone();
                                if u.add_liquidity_with_prefix(b, q).is_err() {
                                    continue;
                                }
                                u.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                                ran += 1;
                                // The rebuild closed the gap, as a swap's does.
                                if vault(&u, target).write_off_recovery_exempt != 0 {
                                    failures.push(format!("amp {amplification}, lambda {lambda}, {target:?} vault: the rebuild kept the exemption"));
                                }
                                let after = bonus(&u);
                                if after > before {
                                    failures.push(format!("amp {amplification}, lambda {lambda}, vaults ({base_hlp},{quote_hlp}), {target:?} vault, {mult}x entry: next swap bonus {before} -> {after}"));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    println!("{ran} prefixed entries beside an exempt write-off gap");
    assert!(ran >= 40, "only {ran} entries ran");
    assert!(failures.is_empty(), "entries made the next swap pay a bonus:\n{}", failures.join("\n"));
}

fn native_terminal_close(m: &Market, target: MarketAsset, slot: u64) -> Result<(Market, bool)> {
    let mut t = m.clone();
    let start = t.operation_start_mark_e18()?;
    let plan = t.prepare_terminal_hlp_waterfall(target, slot, 0, 0)?;
    let receipt = plan.consume(&mut t, u64::MAX)?;
    let point = t.pricing_point_before_loss()?;
    t.book_protocol_interest(ProtocolAuctionSplit::default())?;
    t.finalize_amm_socialized_loss_and_observe_risk(slot, point)?;
    t.cap_risk_at_operation_start(start)?;
    Ok((t, receipt.rebuild.is_some()))
}

fn flash_terminal_close(m: &Market, target: MarketAsset, slot: u64) -> Result<Market> {
    let (quote, _) = m.price_hlp_flash_recovery(target, fee(), fee())?;
    require!(quote.full, ErrorCode::InvalidLiquidationSession);
    let mut f = m.clone();
    f.begin_hlp_flash_recovery(quote)?;
    f.settle_terminal_hlp_flash(quote, u64::MAX, slot)?;
    Ok(f)
}

/// Whether the flash close could run on cash, as it checks it.
fn flash_close_has_cash(m: &Market, target: MarketAsset) -> bool {
    let supply = u128::from(m.base_side.shares.srlp_supply);
    let claim = crate::math::mul_div_u128(u128::from(m.curve_reserve(target).unwrap()), u128::from(vault(m, target).srlp_shares), supply).unwrap();
    u128::from(m.side(target).reserves.cash_reserve) >= claim
}

/// A terminal close beside a surviving vault: burning the closed vault's srLP
/// spreads its claims over the remaining srLP, the survivor's included, while
/// its borrowed leg and the loss leave the pool in the survivor's own asset.
/// The cash-free close rebuilds the survivor at the mark, as the next swap
/// would, and leaves swaps live; where the other srLP cannot pay that rebuild,
/// or the loss would leave an interest deficit, it is refused while a flash
/// close could run on cash, and the flash close then runs. Before, the close
/// passed and every swap was refused (ordinary srLP at 0.368 of supply or less
/// at funding of 150% of the debt, 0.333 at 100%). Ordinary srLP leaves before
/// the freeze or during it.
#[test]
fn the_terminal_close_rebuilds_the_survivor_or_leaves_the_close_to_a_flash_close() {
    let (mut native, mut rebuilt, mut refused, mut basis_refused, mut failures) = (0, 0, 0, 0, Vec::new());
    for exit_after_freeze in [false, true] {
        for amplification in [1_u64, 4, 50] {
            for target in [MarketAsset::Base, MarketAsset::Quote] {
                for keep in [1000_u64, 700, 500, 450, 400, 350, 300, 250, 150, 125, 100, 50] {
                    let label = format!("amp {amplification}, close of the {target:?} vault, {keep}/1000 of ordinary srLP kept (exits {} the freeze)", if exit_after_freeze { "after" } else { "before" });
                    let mut s = hlp_pool_6(amplification, 300_000, 300_000);
                    let thin = |s: &mut Market| {
                        if keep < 1000 {
                            let ordinary = ordinary_srlp(s);
                            s.remove_liquidity(ordinary - ordinary / 1000 * keep).unwrap();
                            s.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
                        }
                    };
                    if !exit_after_freeze {
                        thin(&mut s);
                    }
                    let mut frozen = None;
                    for lift in [10_000_u128, 15_000, 20_000] {
                        let mut t = s.clone();
                        if lift_funding(&mut t, target, lift).is_some() && t.prepare_amm_for_swap(SLOT).is_ok() && t.freeze_negative_hlp_vaults().is_ok() && t.hlp_frozen(target) && !t.hlp_frozen(target.opposite()) {
                            let _ = t.finalize_amm_transition_and_observe_risk(SLOT);
                            frozen = Some(t);
                            break;
                        }
                    }
                    let Some(mut p) = frozen else { continue };
                    if exit_after_freeze {
                        thin(&mut p);
                    }
                    let cash = flash_close_has_cash(&p, target);
                    match native_terminal_close(&p, target, SLOT) {
                        Ok((c, survivor_rebuilt)) => {
                            native += 1;
                            rebuilt += usize::from(survivor_rebuilt);
                            if cash && (c.curve_wiped() || !dust_swaps_pass(&c)) {
                                failures.push(format!("{label}: the close passed beside a flash close that could run, and left the market wiped {} or swaps refused", c.curve_wiped()));
                            }
                            if !c.curve_wiped() && c.share_move_needs_rebuild().unwrap() {
                                failures.push(format!("{label}: the close left a residual pending"));
                            }
                        }
                        Err(e) => {
                            // Refused by the rule only while a flash close has the cash. A
                            // close whose burn leaves no ordinary inventory at the reserve
                            // ratio could not complete before either.
                            let error = format!("{e:?}");
                            if error.contains("HlpCloseNeedsFlash") {
                                refused += 1;
                                if !cash {
                                    failures.push(format!("{label}: refused while the flash close has no cash"));
                                }
                            } else if error.contains("InsufficientLiquidity") {
                                basis_refused += 1;
                            } else {
                                failures.push(format!("{label}: the close {e:?}"));
                            }
                            match flash_terminal_close(&p, target, SLOT) {
                                Ok(f) if f.curve_wiped() || dust_swaps_pass(&f) => {}
                                Ok(_) => failures.push(format!("{label}: the flash close left swaps refused")),
                                Err(e) => failures.push(format!("{label}: the flash close {e:?}")),
                            }
                        }
                    }
                }
            }
        }
    }
    println!("terminal closes: {native} ran ({rebuilt} rebuilt the survivor), {refused} left to a flash close, {basis_refused} could not complete (left to the flash close as before)");
    assert!(native >= 50 && rebuilt >= 20 && refused >= 20, "{native} ran, {rebuilt} rebuilt, {refused} refused");
    assert!(failures.is_empty(), "terminal closes:\n{}", failures.join("\n"));
}

/// Borrowers hold the closed vault's target asset and ordinary srLP leaves
/// during the freeze: whenever the flash close cannot run on cash the
/// cash-free close runs, so some close always books the loss. Refused on the
/// deficit it would leave, it left the vault to a flash close that the cash
/// could no longer pay once 60% of ordinary srLP had left, while every exit in
/// between was paid the value before the loss.
#[test]
fn a_close_always_runs_when_borrowers_hold_the_target_cash() {
    let (mut steps, mut failures) = (0, Vec::new());
    for amplification in [1_u64, 4] {
        for (base_hlp, quote_hlp) in [(300_000_u64, 300_000_u64), (300_000, 0)] {
            let target = MarketAsset::Base;
            let mut start = hlp_pool_6(amplification, base_hlp, quote_hlp);
            start.config.ema_half_life_ms = MIN_HALF_LIFE_MS;
            start.config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS;
            start.config.curve_depth_ema_half_life_ms = MIN_HALF_LIFE_MS;
            start.config.global_health_contribution_cap_bps = 15_000;
            // Public borrows of the target asset, up to what market health allows.
            for _ in 0..40 {
                let cash = start.side(target).reserves.cash_reserve;
                let mut borrowed = false;
                for pct in [50_u64, 20, 10, 5, 2, 1] {
                    let amount = cash / 100 * pct;
                    let collateral = other_side_atoms(&start, target, amount).saturating_mul(4).max(1);
                    let mut trial = start.clone();
                    let mut position = BorrowPosition::default();
                    position.clear_liquidation_auction();
                    if amount > 0
                        && trial.deposit_collateral(&mut position, target.opposite(), collateral).is_ok()
                        && trial.borrow(&mut position, target, amount, 0, SLOT).is_ok()
                        && trial.finalize_amm_transition(SLOT).is_ok()
                        && trial.refresh_risk_at_slot(SLOT).is_ok()
                    {
                        start = trial;
                        borrowed = true;
                        break;
                    }
                }
                if !borrowed {
                    break;
                }
            }
            for lift in [40_000_u128, 60_000, 100_000, 300_000] {
                let mut m = start.clone();
                let slot = SLOT + 1;
                touch(&mut m, slot);
                if lift_funding(&mut m, target, lift).is_none() || m.update_at_slot(slot).is_err() {
                    continue;
                }
                let _ = m.prepare_amm_for_swap(slot);
                if m.freeze_negative_hlp_vaults().is_err() || !m.hlp_frozen(target) {
                    continue;
                }
                let ordinary = ordinary_srlp(&m);
                // What an srLP share is paid during the freeze, and after the
                // close books the loss (whichever close runs), at the mark.
                let price = residual_spot(&m);
                let per_share = |x: &Market| {
                    let n = ordinary_srlp(x) / 100;
                    srlp_exit_with_prefix(x, n).ok().map(|(_, (b, q))| residual_value(x, price, b as i128, q as i128) / n as f64)
                };
                let closed = native_terminal_close(&m, target, slot).map(|(c, _)| c).or_else(|_| flash_terminal_close(&m, target, slot));
                println!(
                    "amp {amplification}, vaults ({base_hlp},{quote_hlp}), lift {lift}: an srLP share is paid {:?} during the freeze and {:?} after the close",
                    per_share(&m),
                    closed.ok().and_then(|c| per_share(&c))
                );
                let mut t = m.clone();
                for step in 0..10 {
                    steps += 1;
                    let native = native_terminal_close(&t, target, slot);
                    let flash = flash_terminal_close(&t, target, slot);
                    if native.is_err() && flash.is_err() {
                        failures.push(format!(
                            "amp {amplification}, vaults ({base_hlp},{quote_hlp}), lift {lift}, {}0% of ordinary srLP out: no close runs (native {:?}, flash {:?})",
                            step,
                            native.err().map(|e| format!("{e:?}").chars().take(60).collect::<String>()),
                            flash.err().map(|e| format!("{e:?}").chars().take(60).collect::<String>())
                        ));
                        break;
                    }
                    let shares = (ordinary / 10).min(ordinary_srlp(&t));
                    let mut u = t.clone();
                    if shares == 0 || u.remove_liquidity_with_prefix(shares).and_then(|_| u.finalize_amm_transition_and_observe_risk(slot)).is_err() {
                        break;
                    }
                    t = u;
                }
            }
        }
    }
    println!("{steps} freeze states checked for a close that runs");
    assert!(steps >= 40, "only {steps} states");
    assert!(failures.is_empty(), "no close ran:\n{}", failures.join("\n"));
}

/// `ordinary_book` values a vault's unpaid funding at the mark even where the
/// integrated state reads none (every vault's claim on its borrowed asset
/// equal to its indexed debt). At one quote unit per base unit, on a pool
/// priced at 150, the book took 150 times the funding's value off its base.
#[test]
fn unpaid_funding_is_valued_at_the_mark_where_the_state_reads_none() {
    let mut m = hlp_pool_6(1, 300_000, 0);
    // A pool priced at 150 quote per base.
    m.quote_side.reserves.live_reserve *= 150;
    m.quote_side.reserves.cash_reserve *= 150;
    m.amm.initialized = false;
    m.prepare_amm_for_swap(SLOT).unwrap();
    // Shares that claim 100 whole quote atoms each, a base vault whose quote
    // claim equals its indexed debt to the nad, and funding owed on top of
    // its recorded leg.
    let atom = m.normalize_amount(1, m.quote_side.asset_decimals).unwrap();
    let quote_atoms = m.curve_reserve(MarketAsset::Quote).unwrap();
    assert_eq!(quote_atoms % 100, 0);
    let supply = quote_atoms / 100;
    m.base_side.shares.srlp_supply = supply;
    m.quote_side.shares.srlp_supply = supply;
    let shares = supply / 10 * 3;
    m.base_hlp_vault.srlp_shares = shares;
    let debt_atoms = u128::from(shares) * 100;
    m.debt.quote_borrow_index_nad = NAD as u128;
    m.base_hlp_vault.debt_shares = debt_atoms;
    let funding_atoms = 1_000_000_u64;
    m.base_hlp_vault.quote_hlp_live_reserve = u64::try_from(debt_atoms).unwrap() - funding_atoms;
    let (state, mark) = m.integrated_curve_state_with_mark_nad().unwrap();
    assert!(mark.is_none(), "the state read a mark");
    let (basis_base, basis_quote) = state.ownership_basis().unwrap();
    let funding = u128::from(funding_atoms) * atom;
    let geometry = m.oracle.runtime.geometry(m.amm.concentrated_curve_cache).unwrap();
    let price = m.execution_spot_at(&geometry, m.ordinary_curve_point_nad().unwrap()).unwrap();
    let book = m.ordinary_book().unwrap().unwrap();
    let expected_base = basis_base - crate::math::mul_div_ceil_u128(funding, PRICE_SCALE, price).unwrap();
    println!("price {price}; funding {funding} nad; book base {} vs valued at the mark {expected_base}", book.base_nad);
    assert_eq!(book.quote_nad, basis_quote + funding);
    assert_eq!(book.base_nad, expected_base);
}

/// The preview's srLP exchange rate is what an exit given the hLP prefix pays
/// per share, residual or not: beside a pending residual the exit settles it
/// first and pays the book's mix, not the reserves'.
#[test]
fn the_srlp_exchange_rate_is_what_a_prefixed_exit_pays() {
    let (mut compared, mut failures) = (0, Vec::new());
    for amplification in [1_u64, 4, 50] {
        for (state, m) in stale_hedge_markets(amplification, 0) {
            let n = ordinary_srlp(&m) / 10;
            let Ok((_, (base, quote))) = srlp_exit_with_prefix(&m, n) else { continue };
            compared += 1;
            for (asset, paid) in [(MarketAsset::Base, base), (MarketAsset::Quote, quote)] {
                let rate = m.srlp_exchange_rate_nad(asset).unwrap();
                let quoted = crate::math::mul_div_u128(rate, u128::from(n), NAD as u128).unwrap();
                // The rate floors to a billionth of an atom per share.
                if quoted.abs_diff(u128::from(paid)) > 2 + u128::from(n) / NAD as u128 {
                    failures.push(format!("amp {amplification}, {state}, {asset:?}: rate quotes {quoted}, the exit paid {paid}"));
                }
            }
        }
    }
    assert!(compared >= 100, "only {compared} exits");
    assert!(failures.is_empty(), "preview rate off:\n{}", failures.join("\n"));
}

/// The junior seed compound is an srLP entry like any other: refused while a
/// vault residual is pending and the hLP prefix is missing; with the prefix it
/// settles the residual first and after itself (beside a held bucket the
/// compound leaves one), so no residual stays pending.
#[test]
fn the_junior_seed_compound_settles_a_residual_with_the_prefix() {
    let (mut refused, mut ran, mut failures) = (0, 0, Vec::new());
    for amplification in [1_u64, 4, 50] {
        for (state, m) in stale_hedge_markets(amplification, 0) {
            if m.amm.frozen_hlp_mask != 0 {
                continue;
            }
            let mut t = m.clone();
            for side in [&mut t.base_side, &mut t.quote_side] {
                let amount = u64::try_from(side.reserves.live_reserve / 10).unwrap();
                side.fees.junior.seed_swap_amount = amount;
                side.fees.swap_fee_liability = amount;
                side.fees.swap_fee_custody_balance = amount;
            }
            if t.share_move_needs_rebuild().unwrap() {
                refused += usize::from(refused_for_the_prefix(&t.clone().compound_junior_seed()));
            }
            let mut u = t.clone();
            let compounded = u
                .rebuild_for_share_move(true)
                .and_then(|_| u.compound_junior_seed_with(true))
                .and_then(|_| u.rebuild_for_share_move(true));
            match compounded {
                Ok(_) => {
                    ran += 1;
                    if u.share_move_needs_rebuild().unwrap() {
                        failures.push(format!("amp {amplification}, {state}: the compound left a residual pending"));
                    }
                }
                Err(e) => failures.push(format!("amp {amplification}, {state}: compound with the prefix {e:?}")),
            }
        }
    }
    println!("junior seed compounds: {ran} with the prefix, {refused} refused without it beside a residual");
    assert!(ran >= 100 && refused >= 50, "{ran} ran, {refused} refused");
    assert!(failures.is_empty(), "junior compounds:\n{}", failures.join("\n"));
}
