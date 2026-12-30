// Signed losses in deposit-token atoms. A positive number reduces NAV.
// Keep a single event ledger even when one order needs many 5k slices.
#[derive(Default, Clone, Copy)]
struct Attribution {
    matched: i128,
    carried: i128,
    earlier: i128,
    fresh: i128,
    flash: i128,
    rebuild: i128,
}

impl Attribution {
    fn total(self) -> i128 {
        self.matched + self.carried + self.earlier + self.fresh + self.flash + self.rebuild
    }
}

fn navs(p: &Inventory) -> [i128; 2] {
    [p.nav(0), p.nav(1)]
}

fn debt(p: &Inventory, j: usize) -> u64 {
    [&p.market.base_hlp_vault, &p.market.quote_hlp_vault][j].debt_principal
}

// Diagnostic gross LP value / equity, using the same mark as the ledger.
// This is a report only. No floating point result feeds back into quotes.
fn gross_multiple(p: &Inventory, j: usize) -> f64 {
    let mut leg = [0; 2];
    leg[1 - j] = i128::from(debt(p, j));
    1. + p.value(j, leg) as f64 / p.nav(j) as f64
}

fn attribute_order(p: &mut Inventory, order: Order, t: &mut Metrics) -> [Attribution; 2] {
    let mut result = [Attribution::default(); 2];
    let start = p.clone();
    let mut carried = p.position;
    let mut left = order.gross;
    while left > 0 {
        let size = left.min(CHUNK);
        left -= size;
        let mut crossed = p.clone();
        let opening = navs(p);
        let old_matches = t.matched;
        p.measured_order(Order { gross: size, ..order }, 0, MARK, t).unwrap();
        assert_eq!(t.returned, 0);
        // Reproduce just the matched part, at the pre-slice mark. If an
        // order crosses flat, any new risk starts after this step.
        let amount = t.matched - old_matches;
        if amount != 0 {
            assert_eq!(carried, crossed.position);
            assert_eq!(crossed.match_counterflow(order.side, amount).0, amount);
            carried = crossed.position;
        }
        for j in 0..2 {
            let row = &mut result[j];
            let old = crossed.value(j, carried[j]) - p.value(j, carried[j]);
            let all = crossed.nav(j) - p.value(j, crossed.position[j]);
            row.matched += opening[j] - crossed.nav(j);
            row.carried += old;
            row.earlier += all - old;
            row.fresh += p.value(j, crossed.position[j]) - p.nav(j);
        }
    }
    // Cross-check the slice attribution directly from the two endpoints.
    // All counterflow preceded any spot movement in this direction.
    for j in 0..2 {
        let row = &result[j];
        let leg = std::array::from_fn(|k| p.position[j][k] - carried[j][k]);
        assert_eq!(row.matched, start.nav(j) - start.value(j, carried[j]));
        assert_eq!(row.carried, start.value(j, carried[j]) - p.value(j, carried[j]));
        assert!((row.earlier + row.fresh + p.value(j, leg)).abs() <= 1);
    }
    result
}

// Attribute a rescue to the gap AFTER the customer that created the
// position. Stop at the first accepted payment. The final order has no
// observed gap. Use the exact same keeper times as the external-only run.
fn gap_fill(
    p: &mut Inventory,
    risk: Risk,
    buyers: Buyers,
    record: Order,
    next: Option<Order>,
    clearing: &mut Clearing,
) -> Option<Terms> {
    let end = next?;
    if buyers.cap == 0 || p.skew(0) == 0 {
        return None;
    }
    assert_eq!(buyers.wait, 0);
    let extra = check_times(record, end).filter(|_| buyers.periodic);
    for (_, slot) in extra.chain(std::iter::once((end.ms, end.slot))) {
        let offer = observe(p, risk, slot);
        if clearing.attempt(p, offer, buyers) {
            return Some(clearing.last_fill.unwrap());
        }
    }
    None
}

fn account_fill(before: &Inventory, p: &Inventory, terms: Terms, result: &mut [Attribution; 2]) {
    assert_eq!(p.curve().mark(), before.curve().mark());
    assert_eq!(p.ordinary, before.ordinary);
    // First settle just the buyer transfers, then isolate any sub-share
    // dust posted on the native ownership rebuild.
    let i = terms.i;
    let o = 1 - i;
    let mut flat = before.position;
    flat[i][i] -= i128::from(terms.cost);
    flat[i][o] += i128::from(terms.debt);
    flat[o][i] -= i128::from(terms.surplus);
    flat[o][o] += i128::from(terms.proceeds);
    for j in 0..2 {
        assert_eq!(flat[j][1 - j], 0);
        result[j].flash = before.nav(j) - flat[j][j];
        result[j].rebuild = flat[j][j] - p.nav(j);
        assert!(result[j].rebuild.abs() <= 8);
        // After the rebuild, debt is the opposite LP claim, which can
        // differ in value from half the LP position away from par.
        let mut leg = [0; 2];
        leg[1 - j] = i128::from(p.ordinary[1 - j]);
        let target = 1. + p.value(j, leg) as f64 / p.ordinary[j] as f64;
        assert!((gross_multiple(p, j) - target).abs() < 1e-7);
    }
}
