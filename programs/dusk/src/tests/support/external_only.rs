// No inventory sale, fee conversion or terminal liquidation through Dusk.
// Settled amounts exist only on a paid flash or when customers clear both
// legs. Otherwise report the signed exposures and mark them explicitly.
const MARK: ExposurePolicy = ExposurePolicy::Marked { stop_bps: 1000 };

#[derive(Clone, Copy)]
struct Buyers {
    cap: u64,
    wait: u64,
    edge: u64,
    periodic: bool,
}

impl Buyers {
    fn bid(self, p: &mut Inventory, risk: Risk) -> Trial<Terms> {
        if self.cap == 0 {
            return Err(Skip::NoBuyer);
        }
        let mut fill = |round_up| {
            p.begin_pair(risk, self.cap, self.edge, round_up).and_then(|s| {
                let paid = s.terms.due();
                s.settle(paid)
            })
        };
        match fill(false) {
            Err(Skip::Ordinary(_)) => fill(true),
            x => x,
        }
    }
}

struct Snapshot {
    principal: [u64; 2],
    fees: [[u64; 2]; 2], // holder, fee asset
    loss: [f64; 2],
}

impl Inventory {
    // Publish fees in a copy, just as the previous replay does. Exposures
    // remain exactly as they were. Neither token gets converted for cash.
    fn snapshot(&self, withdraw: bool) -> Snapshot {
        let mut m = self.market.clone();
        let mut held = self.held;
        m.last_update_slot = SLOT + 1;
        let e = m.swap_fee_eligibility(SLOT + 1).unwrap().0;
        let mut fees = [[0; 2]; 2];
        for (j, shares) in [e.base_hlp_srlp_shares, e.quote_hlp_srlp_shares]
            .into_iter()
            .enumerate()
        {
            m.checkpoint_hlp_yield_from_srlp_shares(ASSETS[j], shares, SLOT + 1)
                .unwrap();
            for i in 0..2 {
                let mut holder = YieldAccount::default();
                holder.token_kind = YieldTokenKind::Hlp.code();
                let (index, interest) = m.hlp_yield_growth_indexes(ASSETS[j], ASSETS[i]);
                holder.accrue(self.receipts[j], index, interest).unwrap();
                fees[j][i] = holder.accrued_swap_fee_amount;
            }
        }
        for i in 0..2 {
            let total = fees[0][i] + fees[1][i] + ordinary_fees(self, i);
            let custody = m.side(ASSETS[i]).fees.swap_fee_custody_balance;
            assert!(custody.checked_sub(total).unwrap() <= 5);
            if withdraw {
                let claims = harvest(self, &mut m, &mut held, i, 0).0;
                assert_eq!(claims, [fees[0][i], fees[1][i]]);
            }
        }
        let mut principal = [0, 1].map(|j| atoms(self.nav(j)));
        if withdraw {
            assert_eq!(self.skew(0), 0);
            let a = redeem_both(self, &mut m.clone(), &mut held.clone(), principal, 0);
            let b = redeem_both(self, &mut m, &mut held, principal, 1);
            for j in 0..2 {
                assert!(a[j].abs_diff(b[j]) <= 16);
                principal[j] = a[j].min(b[j]);
            }
        }
        let loss = std::array::from_fn(|j| {
            let marked_fees = atoms(self.value(j, fees[j].map(i128::from)));
            100. * (1. - (principal[j] + marked_fees) as f64 / self.receipts[j] as f64)
        });
        Snapshot { principal, fees, loss }
    }

    // A separate all-holder withdrawal request with no other trades.
    // No principal redemption is counted if the offered flash cannot fill.
    fn exit_probe(&self, risk: Risk, buyers: Buyers) -> (&'static str, Option<Snapshot>) {
        let mut p = self.clone();
        let status = if p.skew(0) == 0 {
            p.settle_target(&mut ownership_hedge::Totals::default());
            "flat"
        } else {
            match buyers.bid(&mut p, risk) {
                Ok(_) => "paid",
                Err(Skip::NoBuyer) => return ("no_bid", None),
                Err(Skip::Ineligible) => return ("ineligible", None),
                Err(Skip::Ordinary(_)) => return ("sr_guard", None),
                Err(e) => panic!("unexpected payment failure {e:?}"),
            }
        };
        (status, Some(p.snapshot(true)))
    }
}

// Inter-order schedule. Optional extra attempts during a long gap use
// only the last observed spot and elapsed slots. No incoming order is used
// to pay for a rescue. A rejection cannot move either vault's inventory.
#[derive(Default)]
struct Clearing {
    last_fill: Option<Terms>,
    trades: u64,
    no_bid: u64,
    blocked: u64,
    ineligible: u64,
    paid: [u64; 2],
    attempts: u64,
}

impl Clearing {
    fn attempt(&mut self, p: &mut Inventory, risk: Risk, buyers: Buyers) -> bool {
        let held = p.held;
        let positions = p.position;
        let book = p.ordinary;
        let fees = [0, 1].map(|j| ordinary_fees(p, j));
        self.attempts += 1;
        let result = buyers.bid(p, risk);
        assert_eq!(book, p.ordinary);
        assert_eq!(fees, [0, 1].map(|j| ordinary_fees(p, j)));
        match result {
            Ok(fill) => {
                self.last_fill = Some(fill);
                self.trades += 1;
                self.paid[1 - fill.i] += fill.due();
                assert_eq!(p.skew(0), 0);
                return true;
            }
            Err(Skip::NoBuyer) => self.no_bid += 1,
            Err(Skip::Ineligible) => self.ineligible += 1,
            Err(Skip::Ordinary(_)) => self.blocked += 1,
            Err(e) => panic!("unexpected failure {e:?}"),
        }
        assert_eq!(p.held, held);
        assert_eq!(p.position, positions);
        false
    }
}

fn price_probe(p: &Inventory, route: ExposurePolicy, side: usize) -> f64 {
    let mut t = Metrics::default();
    p.clone()
        .measured_order(
            Order {
                slot: SLOT,
                ms: 0,
                side,
                gross: 1_000 * UNIT,
            },
            0,
            route,
            &mut t,
        )
        .unwrap();
    assert_eq!((t.returned, t.matched), (0, 0));
    100. * (t.plain / t.actual - 1.)
}

// Interpolate observed slot gaps for additional keeper opportunities.
// Only timing is used. Always quote against the previous model price.
fn check_times(previous: Order, next: Order) -> impl Iterator<Item = (u64, u64)> {
    let gap = next.ms - previous.ms;
    [0, 60, 300, 600, 1800, 3600, 7200, 21600u64]
        .into_iter()
        .map(|s| s * 1000)
        .take_while(move |&ms| ms < gap)
        .map(move |ms| {
            (
                previous.ms + ms,
                previous.slot + share(next.slot - previous.slot, ms, gap),
            )
        })
}

// One independent all-vault exit at each order. Once requested, no
// additional customer risk can go to hLP. Ordinary LPs handle only the
// actual unmatched customer remainder. The history may end before payout.
fn queued_exit(
    mut p: Inventory,
    records: &[Order],
    mut risk: Risk,
    buyers: Buyers,
) -> (&'static str, usize, u64, Option<Snapshot>) {
    let mut t = Metrics::default();
    let start = records[0].ms;
    for (k, row) in records[1..].iter().enumerate() {
        if buyers.periodic {
            for (ms, slot) in check_times(records[k], *row) {
                let (_, paid) = p.exit_probe(observe(&p, risk, slot), buyers);
                if paid.is_some() {
                    return ("flash", k, ms - start, paid);
                }
            }
        }
        risk = observe(&p, risk, row.slot);
        if buyers.cap > 0 {
            let (_, paid) = p.exit_probe(risk, buyers);
            if paid.is_some() {
                return ("flash", k, row.ms - start, paid);
            }
        }
        let before = p.position;
        let mark = p.curve().mark();
        p.measured_order(*row, 0, ExposurePolicy::Waiting, &mut t).unwrap();
        assert_eq!(t.returned, 0);
        for j in 0..2 {
            let remaining = p.position[j][1 - j];
            assert!(remaining.abs() <= before[j][1 - j].abs());
            assert!(remaining == 0 || remaining.signum() == before[j][1 - j].signum());
        }
        if p.skew(0) == 0 {
            let (_, paid) = p.exit_probe(risk, CUSTOMERS);
            assert!(paid.is_some());
            return ("customer", k + 1, row.ms - start, paid);
        }
        if p.skew(row.side) < 0 {
            assert_eq!(mark, p.curve().mark());
        }
        risk = observe(&p, risk, row.slot);
    }
    ("open", records.len() - 1, records.last().unwrap().ms - start, None)
}
