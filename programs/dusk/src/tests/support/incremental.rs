// Research only. Price existing residuals with actual counterflow first.
// Trades that add exposure also sell a volume-dependent fraction back to
// the ordinary curve. Every such sale debits the participating vaults.
const CHUNK: u64 = 5_000 * UNIT;
const BPS: u64 = 10_000;
const FULL_RATE_AT: u64 = 1_000; // 10% of the opening receipt amount at par

#[derive(Clone, Copy)]
struct Policy {
    horizon: u64,        // Net input tokens (atoms) over which an old position decays.
    peak: u64,           // Maximum additional fee in bp.
    budget: Option<u64>, // Share of this trade's hLP input available to resell.
}

#[derive(Default, Clone, Copy)]
struct Flow {
    gross: u64,
    net: u64,
    out: u64,
    premium: u64,
    directed: [u64; 2],
    matched: u64,
    returned: u64,
}

impl Inventory {
    fn units(&self) -> [u64; 2] {
        [
            self.market.base_hlp_vault.srlp_shares,
            self.market.quote_hlp_vault.srlp_shares,
        ]
    }

    // Both residuals are positive in the direction which built the
    // inventory, negative in the one that repays it. Token quantities
    // are comparable here only because the cohort starts at par.
    fn skew(&self, i: usize) -> i128 {
        self.position[1 - i][i] - self.position[i][1 - i]
    }

    // The gross debit includes a floor preserving ordinary per-share
    // revenue under the existing pro-rata fee index. Price the risky part
    // on the mean of current and projected residuals. Never charge a
    // matched portion. All arithmetic is in input atoms.
    fn charges(&self, i: usize, gross: u64, policy: Policy, active: u64) -> (u64, u64) {
        let eligible = self.market.swap_fee_eligibility(SLOT).unwrap().0.srlp_supply;
        let ordinary = (gross * 30).div_ceil(BPS);
        let base = u64::try_from((u128::from(ordinary) * u128::from(eligible)).div_ceil(u128::from(RESERVE))).unwrap();
        let receipt = self.receipts.iter().sum::<u64>();
        if receipt == 0 || policy.peak == 0 {
            return (base, 0);
        }
        let net = gross.saturating_sub(base);
        let available = self.opposing_budget(i);
        let risky = net.saturating_sub(available);
        let added = share(risky, active, RESERVE + active);
        let old = atoms(self.skew(i).max(0));
        let cap = share(receipt, FULL_RATE_AT, BPS).max(1);
        let average = (old.min(cap) + (old + added).min(cap)).div_ceil(2);
        let premium = (u128::from(risky) * u128::from(policy.peak) * u128::from(average))
            .div_ceil(u128::from(BPS) * u128::from(cap));
        (base, u64::try_from(premium).unwrap())
    }

    fn opposing_budget(&self, i: usize) -> u64 {
        let o = 1 - i;
        let needed = self.position[o][i];
        let surplus = self.position[i][o];
        if needed >= 0 && surplus <= 0 {
            return 0;
        }
        assert!(needed <= 0 && surplus >= 0);
        let p = self.curve().mark();
        let (num, den) = if i == 0 { (PRICE_SCALE, p) } else { (p, PRICE_SCALE) };
        atoms(-needed) + u64::try_from((surplus as u128 * num).div_ceil(den)).unwrap()
    }

    // Use the incoming trader's tokens to retire actual open positions.
    // One vault needs exact input token units, the other sells a known
    // surplus. Each gets its pro-rata part of the counterorder at the
    // current mark. Rounding favours the vaults. No fabricated orders.
    fn match_counterflow(&mut self, i: usize, net: u64) -> (u64, u64) {
        let budget = self.opposing_budget(i);
        if budget == 0 {
            return (0, 0);
        }
        let o = 1 - i;
        let amount = net.min(budget);
        let short = atoms(-self.position[o][i]);
        let surplus = atoms(self.position[i][o]);
        let repaid = share(amount, short, budget);
        let converted = amount - repaid;
        let p = self.curve().mark();
        let (num, den) = if i == 0 { (p, PRICE_SCALE) } else { (PRICE_SCALE, p) };
        let at_spot = |v: u64| u64::try_from(u128::from(v) * num / den).unwrap();
        let paid = at_spot(repaid);
        let sold = surplus.min(at_spot(converted));
        assert!(self.position[o][o] >= i128::from(paid));
        self.position[o][i] += i128::from(repaid);
        self.position[o][o] -= i128::from(paid);
        self.position[i][i] += i128::from(converted);
        self.position[i][o] -= i128::from(sold);
        if amount == budget {
            assert_eq!(self.skew(i), 0);
        }
        (amount, paid + sold)
    }

    // Execute on the whole funded position. Homogeneity gives each
    // participant the same rate through all of the piecewise bands.
    // Sell a fraction of both signed residuals at one common price.
    fn carry(&mut self, i: usize, net: u64, policy: Policy, units: [u64; 2], unwind: bool) -> Option<(u64, u64)> {
        if net == 0 {
            return Some((0, 0));
        }
        let o = 1 - i;
        let horizon = policy.horizon;
        let old = [atoms(self.position[o][i]), atoms(-self.position[i][o])];
        let curve = self.curve();
        let total = RESERVE + units[0] + units[1];
        let contributed = units.map(|v| share(net, v, total));
        let dx = net - contributed[0] - contributed[1];
        let dy = curve.sell(i, dx);
        self.ordinary[i] += dx;
        self.ordinary[o] -= dy;
        let mut out = dy;
        for (j, amount) in contributed.into_iter().enumerate() {
            let paid = share(dy, amount, dx);
            self.position[j][i] += i128::from(amount);
            self.position[j][o] -= i128::from(paid);
            out += paid;
        }
        assert!(self.curve().scale + 8 * ATOM >= curve.scale);
        if policy.budget == Some(0) {
            return Some((out, 0));
        }
        // Trapezoidal step for dR/dx = new inventory per token - R/H.
        // x is actual net traded volume, not a count of transactions.
        // Return (old + pre-return) * dx / (2H + dx). No timer moves spot.
        let pre = [atoms(self.position[o][i]), atoms(-self.position[i][o])];
        assert!(net <= 2 * horizon);
        let [mut fixed, mut required] = std::array::from_fn(|k| share(old[k] + pre[k], net, 2 * horizon + net));
        // On a long run, the scheduled sale can exceed the entire new
        // hLP fill. Bound its input. At the worst average price allowed
        // by this budget, scale both legs by one common fraction.
        // In the runoff comparison legacy positions keep the former
        // hedge budget even if new participation has declined.
        let room = if unwind {
            let all = self.units();
            let denom = RESERVE + all[0] + all[1];
            share(net, all[0], denom) + share(net, all[1], denom)
        } else {
            net - dx
        };
        let budget = policy.budget.map(|bps| share(room, bps, BPS));
        if let Some(x) = budget {
            let y = self.curve().sell(i, x);
            let allowed = u128::from(x) * u128::from(y);
            let needed = u128::from(fixed) * u128::from(y) + u128::from(required) * u128::from(x);
            if x == 0 || y == 0 {
                return Some((out, 0));
            }
            if needed > allowed {
                let scale = |v: u64| u64::try_from(mul_div_u128(v.into(), allowed, needed).unwrap()).unwrap();
                fixed = scale(fixed);
                required = scale(required);
            }
        }
        assert!(fixed <= pre[0] && required <= pre[1]);
        if fixed == 0 && required == 0 {
            return Some((out, 0));
        }
        let before = self.curve().scale;
        let (eq, book) = self.close_amounts(i, fixed, required)?;
        let returned = book[i] - self.ordinary[i];
        if let Some(max) = budget {
            assert!(returned <= max);
        }
        self.ordinary = book;
        self.position[i][i] = i128::from(eq[i]);
        self.position[o][o] = i128::from(eq[o]);
        self.position[o][i] -= i128::from(fixed);
        self.position[i][o] += i128::from(required);
        assert!(self.curve().scale + 8 * ATOM >= before);
        Some((out, returned))
    }

    // The vault needing exact output pays the worst price when the
    // surplus seller exits first. A joint clearing can still be covered
    // after this standalone exit has stopped being payable.
    fn standalone_covered(&self, i: usize) -> bool {
        let o = 1 - i;
        let required = atoms(-self.position[i][o]);
        if required == 0 {
            return true;
        }
        let fixed = atoms(self.position[o][i]);
        let mut book = self.ordinary;
        book[i] += fixed;
        book[o] -= self.curve().sell(i, fixed);
        let after = self.curve_at(book);
        after.sell(i, atoms(self.position[i][i])) >= required
    }

    // Keep stress paths atomic, including if an exit becomes unfunded.
    // A stopped simulation reports the case, it is not a live exit gate.
    fn incremental(
        &mut self,
        i: usize,
        gross: u64,
        policy: Policy,
        chunk: u64,
    ) -> std::result::Result<Flow, &'static str> {
        self.with_exposure_policy(i, gross, policy, chunk, ExposurePolicy::Shared)
    }

    fn with_exposure_policy(
        &mut self,
        i: usize,
        gross: u64,
        policy: Policy,
        chunk: u64,
        route: ExposurePolicy,
    ) -> std::result::Result<Flow, &'static str> {
        assert!(chunk > 0 && policy.peak < BPS);
        let mut next = self.clone();
        let mut flow = Flow::default();
        while flow.gross < gross {
            let size = chunk.min(gross - flow.gross);
            let risk = next.exposure_for(i, route);
            let (base, premium) = next.charges(i, size, policy, risk.units[0] + risk.units[1]);
            let net = size.checked_sub(base + premium).ok_or("fee")?;
            if net == 0 {
                return Err("fee");
            }
            let (matched, paid) = next.match_counterflow(i, net);
            let (out, returned) = next
                .carry(i, net - matched, policy, risk.units, route.runoff())
                .ok_or("partial")?;
            let direction = if next.skew(i) >= 0 { i } else { 1 - i };
            if paid + out > next.market.side(ASSETS[1 - i]).reserves.cash_reserve {
                return Err("cash");
            }
            // Keep the original close coverage check unless the scenario
            // explicitly forbids liquidation into this market, even on exit.
            let equity = next.risk_equity(direction, route).ok_or("joint")?;
            if matches!(route, ExposurePolicy::Marked { .. } | ExposurePolicy::Waiting) {
                assert_eq!(policy.budget, Some(0));
                assert_eq!(returned, 0);
            } else if !next.standalone_covered(direction) {
                return Err("last_exit");
            }
            if route == ExposurePolicy::Shared || premium == 0 {
                next.post_with_premium(i, size, base, premium, paid + out);
            } else {
                assert_eq!(direction, i);
                let final_exposure = next.close_weights(i, equity);
                let weights = std::array::from_fn(|j| risk.weights[j] + final_exposure[j]);
                next.post_cash(i, size - premium, base, paid + out);
                let allocation = next.assign_premium(i, premium, weights);
                for (total, credited) in flow.directed.iter_mut().zip(allocation) {
                    *total += credited;
                }
            }
            next.install();
            flow.gross += size;
            flow.net += net;
            flow.out += paid + out;
            flow.matched += matched;
            flow.premium += premium;
            flow.returned += returned;
        }
        *self = next;
        Ok(flow)
    }
}
