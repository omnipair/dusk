// Fixed-cohort one-way simulation. Eligibility and fee time stay fixed.
// Arb latency is volume between opportunities, not a fabricated clock.
// A missing buyer leaves a signed residual until an actual transfer.
#[derive(Clone, Copy)]
struct Schedule {
    every: u64,      // in CHUNKs, zero means offline
    capacity: u64,   // base atoms per arrival, never banked
    orders_bps: u64, // independent buyers as a fraction of seller net
    premium_bps: u64,
    stop_bps: u64,
    trim_bps: u64,      // optional sale trigger measured against each deposit
    inventory_bps: u64, // optional additional fade, in each deposit token
}

#[derive(Default, Clone, Copy)]
struct Fill {
    base: u64,
    quote: u64,
}

#[derive(Default, Clone, Copy)]
struct History {
    gross: u64,
    net: u64,
    paid: u64,
    premium: u64,
    routed: [u64; 2],
    customer: Fill,
    arb: Fill,
    peak_open: u64,
    max_fee: u64,
    returned: u64,
}

impl Inventory {
    // Base hLP owes quote. Quote hLP owns base. Match a common fraction
    // of both tickets. Buyers pay the live mark, less the specified edge.
    fn fill_pending(&mut self, limit: u64, edge: u64) -> Fill {
        let p = self.curve().mark() * u128::from(BPS - edge) / u128::from(BPS);
        let cost = |y: u64| u64::try_from((u128::from(y) * PRICE_SCALE).div_ceil(p)).unwrap();
        let owed = atoms(-self.position[0][1]);
        let owned = atoms(self.position[1][0]);
        let required = cost(owed) + owned;
        if required == 0 || limit == 0 {
            return Fill::default();
        }
        let amount = limit.min(required);
        let y = share(owed, amount, required);
        let x = share(owned, amount, required);
        let payment = cost(y);
        let proceeds = u64::try_from(u128::from(x) * p / PRICE_SCALE).unwrap();
        let buy = Fill {
            base: payment + x,
            quote: y + proceeds,
        };
        assert!(buy.base <= amount);
        if buy.quote == 0 {
            return Fill::default();
        }
        assert!(u128::from(buy.quote) * PRICE_SCALE <= u128::from(buy.base) * p);
        self.position[0][0] -= i128::from(payment);
        self.position[0][1] += i128::from(y);
        self.position[1][0] -= i128::from(x);
        self.position[1][1] += i128::from(proceeds);
        self.market.side_mut(Base).debit_reserve(buy.base, true).unwrap();
        self.market.side_mut(Quote).credit_reserve(buy.quote, true).unwrap();
        self.held[0] -= buy.base;
        self.held[1] += buy.quote;
        if required <= limit {
            assert_eq!(self.skew(0), 0);
        }
        buy
    }

    fn participation(&self, s: Schedule, close: [u64; 2]) -> [u64; 2] {
        let fade = Fade {
            stop_bps: s.stop_bps,
            runoff: false,
        };
        let mut weights = [0; 2];
        for j in 0..2 {
            if self.receipts[j] == 0 {
                continue;
            }
            let mut fraction = fade.fraction(self.receipts[j], close[j]);
            if s.inventory_bps > 0 {
                // How much of the target token must still be converted at
                // executable size? This is not available fee collateral.
                let open = atoms(self.position[j][j]).abs_diff(close[j]);
                let max = share(self.receipts[j], s.inventory_bps, BPS);
                fraction = fraction.min(share(BPS, max.saturating_sub(open), max));
            }
            weights[j] = fraction;
        }
        weights
    }

    // Optional fallback. Sell only the portion above a per-vault
    // exposure trigger. Use the real curve, never the marginal mark.
    // This is a trigger, not a guarantee of the post-trade loss.
    pub(super) fn trim_pending(&mut self, i: usize, trigger: u64) -> Option<u64> {
        let o = 1 - i;
        if trigger == 0 || self.skew(i) == 0 {
            return Some(0);
        }
        let equity = self.joint_close(i)?.0;
        let excess = |j: usize, v: u64| {
            let exposure = atoms(self.position[j][j]).abs_diff(equity[j]);
            let threshold = share(self.receipts[j], trigger, BPS);
            if exposure <= threshold {
                0
            } else {
                v - share(v, threshold, exposure)
            }
        };
        let fixed = excess(o, atoms(self.position[o][i]));
        let required = excess(i, atoms(-self.position[i][o]));
        if fixed + required == 0 {
            return Some(0);
        }
        let before = self.curve().scale;
        let (remaining, book) = self.close_amounts(i, fixed, required)?;
        let sold = book[i] - self.ordinary[i];
        self.ordinary = book;
        self.position[0][0] = i128::from(remaining[0]);
        self.position[1][1] = i128::from(remaining[1]);
        self.position[o][i] -= i128::from(fixed);
        self.position[i][o] += i128::from(required);
        assert!(self.curve().scale + 8 * ATOM >= before);
        Some(sold)
    }

    // Separately test whether a holder could exit before a delayed fill.
    // Any unpayable path stops here, with no bailout or partial commit.
    fn verify_lag(&mut self) -> std::result::Result<(), &'static str> {
        if self.position[0][0] < 0 || self.position[1][1] < 0 {
            return Err("equity");
        }
        if self.joint_close(0).is_none() {
            return Err("joint");
        }
        if !self.standalone_covered(0) {
            return Err("last_exit");
        }
        if self.skew(0) == 0 {
            self.settle_target(&mut ownership_hedge::Totals::default());
        } else {
            self.install();
        }
        Ok(())
    }

    fn delayed_slice(
        &mut self,
        size: u64,
        s: Schedule,
        arrive: bool,
        t: &mut History,
    ) -> std::result::Result<(), &'static str> {
        let before = self.joint_close(0).unwrap().0;
        let weights = self.close_weights(0, before);
        let fraction = self.participation(s, before);
        let units = self.units();
        let active = std::array::from_fn(|j| share(units[j], fraction[j], BPS));
        // Only a funded fill retires the exposure. Zero same-curve
        // resale budget keeps the incremental model's passive spot leg.
        let fees = Policy {
            peak: s.premium_bps,
            budget: Some(0),
            ..NORMAL
        };
        let (fee, premium) = self.charges(0, size, fees, active[0] + active[1]);
        let net = size - fee - premium;
        let prev = self.held;
        let opening = self.curve().mark();
        let (out, returned) = self.carry(0, net, fees, active, false).unwrap();
        assert_eq!(returned, 0);
        if self.market.side(Quote).reserves.cash_reserve < out {
            return Err("cash");
        }
        self.post_cash(0, size - premium, fee, out);
        let mark = self.curve().mark();
        // Pre- and post-sale ticket sizes in base. Include inventory that
        // an arriving buyer is about to take, even if the close is full.
        let base_needed =
            u64::try_from((u128::from(atoms(-self.position[0][1])) * PRICE_SCALE).div_ceil(mark)).unwrap();
        let base_owned = atoms(self.position[1][0]);
        let after = [base_needed, base_owned];
        if premium > 0 {
            let split = self.assign_premium(0, premium, [weights[0] + after[0], weights[1] + after[1]]);
            for j in 0..2 {
                t.routed[j] += split[j];
            }
        }
        let cap = share(net, s.orders_bps, BPS);
        let customer = self.fill_pending(cap, 0);
        assert!(u128::from(customer.quote) * PRICE_SCALE <= u128::from(cap) * opening);
        let outside = if arrive {
            self.fill_pending(s.capacity, 5)
        } else {
            Fill::default()
        };
        assert_eq!(self.curve().mark(), mark);
        assert_eq!(
            self.held,
            [
                prev[0] + size - outside.base - customer.base,
                prev[1] + outside.quote + customer.quote - out
            ]
        );
        t.returned += self.trim_pending(0, s.trim_bps).ok_or("trim")?;
        self.verify_lag()?;
        t.gross += size;
        t.net += net;
        t.paid += out;
        t.premium += premium;
        assert_eq!(t.routed[0] + t.routed[1], t.premium);
        t.max_fee = t.max_fee.max((BPS * premium).div_ceil(size));
        t.customer.base += customer.base;
        t.customer.quote += customer.quote;
        t.arb.base += outside.base;
        t.arb.quote += outside.quote;
        t.peak_open = t.peak_open.max(base_needed + base_owned - customer.base);
        Ok(())
    }
}
