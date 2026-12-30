include!("spot_orders.rs");

#[derive(Default, Clone)]
struct Metrics {
    gross: [u64; 2],
    net: u64,
    matched: u64,
    premium: u64,
    directed: [[u64; 2]; 2], // receiving vault, fee token
    returned: u64,
    buys: u64,
    actual: f64,
    plain: f64,
    unmatched: f64,
    worst: [f64; 2],
    max_order_diff: u64,
}

impl Inventory {
    fn open_side(&self) -> usize {
        usize::from(self.skew(0) < 0)
    }

    // Explicit, fully funded external transfer for BOTH legs, conditional
    // on a buyer existing. It is deliberately separate from flash rescue.
    fn outside(&mut self) {
        let i = self.open_side();
        let o = 1 - i;
        let mark = self.curve().mark();
        let rate = if i == 0 { mark } else { PRICE_SCALE * PRICE_SCALE / mark };
        let rate = rate * 9995 / 10000;
        let owed = atoms(-self.position[i][o]);
        let surplus = atoms(self.position[o][i]);
        let cost = u64::try_from((u128::from(owed) * PRICE_SCALE).div_ceil(rate)).unwrap();
        let proceeds = u64::try_from(u128::from(surplus) * rate / PRICE_SCALE).unwrap();
        self.position[i][i] -= i128::from(cost);
        self.position[o][o] += i128::from(proceeds);
        self.position[o][i] = 0;
        self.position[i][o] = 0;
        self.market
            .side_mut(ASSETS[i])
            .debit_reserve(cost + surplus, true)
            .unwrap();
        self.market
            .side_mut(ASSETS[o])
            .credit_reserve(owed + proceeds, true)
            .unwrap();
        self.held[i] -= cost + surplus;
        self.held[o] += owed + proceeds;
        self.settle_target(&mut ownership_hedge::Totals::default());
        assert_eq!(self.curve().mark(), mark);
    }

    fn historical_order(
        &mut self,
        order: Order,
        trigger: u64,
        t: &mut Metrics,
    ) -> std::result::Result<(), &'static str> {
        self.measured_order(order, trigger, EXAMPLE, t)
    }

    fn measured_order(
        &mut self,
        order: Order,
        trigger: u64,
        route: ExposurePolicy,
        t: &mut Metrics,
    ) -> std::result::Result<(), &'static str> {
        let i = order.side;
        let mut left = order.gross;
        while left > 0 {
            let size = left.min(CHUNK);
            let before = self.curve();
            let policy = Policy {
                budget: Some(0),
                ..NORMAL
            };
            let opening = self.ordinary;
            let f = self.with_exposure_policy(i, size, policy, CHUNK, route)?;
            assert_eq!(f.returned, 0);
            let d = self.open_side();
            let returned = if trigger == 0 {
                // The ordinary book can only move along the customer trade.
                let dx = self.ordinary[i] - opening[i];
                assert!(dx <= f.net - f.matched);
                assert_eq!(opening[1 - i] - self.ordinary[1 - i], before.sell(i, dx));
                0
            } else {
                self.trim_pending(d, trigger).ok_or("trim")?
            };
            if returned > 0 {
                self.joint_close(d).ok_or("joint_after")?;
                if !self.standalone_covered(d) {
                    return Err("last_exit_after");
                }
                self.install();
            }
            let movement = |price: u128| (price as f64 / before.mark() as f64).ln().abs();
            t.actual += movement(self.curve().mark());
            t.plain += movement(reference(before, i, f.net, 0).1);
            if f.net > f.matched {
                t.unmatched += movement(reference(before, i, f.net - f.matched, 0).1);
            }
            t.gross[i] += size;
            t.net += f.net;
            t.matched += f.matched;
            t.premium += f.premium;
            for (fees, credit) in t.directed.iter_mut().zip(f.directed) {
                fees[i] += credit;
            }
            assert_eq!(f.premium, f.directed.iter().sum::<u64>());
            t.returned += returned;
            left -= size;
        }
        assert!(ordinary_fees(self, i) + 1 >= share(t.gross[i], 30, BPS));
        Ok(())
    }

    // Both fee currencies, both exit orders. Sell each cross-token claim
    // through the post-exit ordinary market. Report the worse conversion
    // order for each depositor, without recycling any conversion fees.
    fn realized(&self, t: &mut Metrics) -> ([u64; 2], [f64; 2]) {
        let (mut m, expected) = self.settled(self.open_side());
        m.last_update_slot = SLOT + 1;
        let e = m.swap_fee_eligibility(SLOT + 1).unwrap().0;
        for (j, shares) in [e.base_hlp_srlp_shares, e.quote_hlp_srlp_shares]
            .into_iter()
            .enumerate()
        {
            m.checkpoint_hlp_yield_from_srlp_shares(ASSETS[j], shares, SLOT + 1)
                .unwrap();
        }
        let payout = |first: usize| {
            let mut held = self.held;
            let mut market = m.clone();
            let fees: [_; 2] = std::array::from_fn(|i| harvest(self, &mut market, &mut held, i, first).0);
            let principal = redeem_both(self, &mut market, &mut held, expected, first);
            let mut total = principal;
            for j in [first, 1 - first] {
                total[j] += fees[j][j] + convert(&mut market, &mut held, 1 - j, fees[1 - j][j]);
            }
            (principal, total)
        };
        let a = payout(0);
        let b = payout(1);
        let net = std::array::from_fn(|j| {
            let diff = a.0[j].abs_diff(b.0[j]);
            assert!(diff <= 16);
            t.max_order_diff = t.max_order_diff.max(diff);
            let loss = 100. * (1. - a.1[j].min(b.1[j]) as f64 / self.receipts[j] as f64);
            t.worst[j] = t.worst[j].max(loss);
            loss
        });
        (a.0, net)
    }
}
