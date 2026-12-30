// Two independent 2x LP/debt markets. All amounts here are atoms.
// Each vault's debt asset plays the role of the financing coin. The
// adapted oracle is live proportional LP value at the final Dusk mark.
#[derive(Clone, Copy)]
struct Venue {
    outside_bps: u64,
    leverage_fee_bps: u64,
    premium_bps: u64,
    step: u64,
}

#[derive(Default, Clone, Copy)]
struct Ticket {
    // Signed cash changes from the vault's perspective, after the LP
    // mint/burn and debt issue/repayment have been netted by token.
    cash: [i64; 2],
    lp_delta: i64,
    debt_delta: i64,
    edge: u64,
    ratio_ppm: u64,
}

fn token_value(amount: u64, asset: usize, price: u128) -> u64 {
    let (n, d) = if asset == 0 {
        (price, PRICE_SCALE)
    } else {
        (PRICE_SCALE, price)
    };
    u64::try_from(u128::from(amount) * n / d).unwrap()
}

// L=2 gives LEV_RATIO=4/9. Use the larger root of the LEVAMM
// invariant in debt-token units. Recompute it after every trade.
fn anchor(value: u64, debt: u64) -> Option<u64> {
    let v = u128::from(value);
    let disc = (81 * v * v).checked_sub(144 * v * u128::from(debt))?;
    u64::try_from((9 * v + disc.isqrt()) / 8).ok()
}

fn difference(a: u64, b: u64) -> i64 {
    i64::try_from(i128::from(a) - i128::from(b)).unwrap()
}

// A price-taking arbitrageur maximizes the marked value received less
// the input. Both sides of the virtual product have equal *marginal*
// value after fees at the optimum. If the edge cannot pay the fee, skip.
fn ticket(j: usize, book: [u64; 2], price: u128, lp: u64, debt: u64, fee: u64) -> Option<Ticket> {
    if lp == 0 {
        assert_eq!(debt, 0);
        return Some(Ticket::default());
    }
    let k = 1 - j;
    let value = |shares: u64| share(book[k], shares, RESERVE) + token_value(share(book[j], shares, RESERVE), j, price);
    let v = value(lp);
    let x0 = anchor(v, debt)?;
    let x = x0.checked_sub(debt)?;
    let target =
        u64::try_from((u128::from(x) * u128::from(v) * u128::from(BPS - fee) / u128::from(BPS)).isqrt()).unwrap();
    let mut l = lp;
    let mut d = debt;
    if target > x {
        // Arbitrageur supplies debt token and buys LP, which is burned.
        let paid = target - x;
        let burn = share(share(lp, paid, target), BPS - fee, BPS);
        l -= burn;
        d = d.checked_sub(paid)?;
    } else if target > v {
        // Arbitrageur mints LP proportionally and sells it for debt token.
        let mint = share(lp, target - v, v);
        l += mint;
        d += share(share(x, mint, l), BPS - fee, BPS);
    }
    let ratio = |units: u64, due: u64| share(due, 1_000_000, value(units));
    let idle = Ticket {
        ratio_ppm: ratio(lp, debt),
        ..Ticket::default()
    };
    if l == lp || d == debt {
        return Some(idle);
    }
    let v_after = value(l);
    // Check the 1/16 to 17/32 safety interval or same-side recovery.
    let improving = (v_after > 2 * d && v > 2 * debt || v_after <= 2 * d && v <= 2 * debt)
        && ratio(l, d).abs_diff(500_000) < idle.ratio_ppm.abs_diff(500_000);
    if !improving && (16 * d < v_after || 32 * d > 17 * v_after) {
        return None;
    }
    let mut cash = book.map(|b| difference(share(b, l, RESERVE), share(b, lp, RESERVE)));
    cash[k] -= difference(d, debt);
    // Both vaults use a common numeraire in this directional experiment.
    // Reject tickets losing money at the assumed external price,
    // even if their continuous version was profitable.
    // This one-way simulation supports only sales of base by the vaults.
    assert!(cash[0] < 0 && cash[1] > 0);
    let base_sold = cash[0].unsigned_abs();
    let quote_paid = cash[1].unsigned_abs();
    let gain = token_value(base_sold, 0, price).saturating_sub(quote_paid);
    if gain == 0 {
        return Some(idle);
    }
    let after = anchor(v_after, d)?;
    assert!(after + 16 >= x0);
    Some(Ticket {
        cash,
        lp_delta: difference(l, lp),
        debt_delta: difference(d, debt),
        edge: gain,
        ratio_ppm: ratio(l, d),
    })
}

struct Clearing {
    book: [u64; 2],
    positions: [[i128; 2]; 2],
    tickets: [Ticket; 2],
    user_in: u64,
    user_out: u64,
    external_base: u64,
    external_quote: u64,
    external_profit: u64,
    combined_in: u64,
    combined_out: u64,
}

#[derive(Default)]
struct Execution {
    net: u64,
    output: u64,
    premium: u64,
    external_base: u64,
    external_quote: u64,
    recycled: u64,
    required_quote: u64,
    profit: u64,
    max_dust: u64,
    max_deviation: u64,
    lp_volume: [u64; 2],
    debt_volume: [u64; 2],
}

impl Inventory {
    // Solve for *all* base going through the fully funded spot pool.
    // Given the ordinary portion, the LP amounts and new leverage quotes
    // follow directly. A linear share mint/burn preserves this spot.
    fn endpoint(&self, curve: Curve, z: u64, venue: Venue) -> Option<Clearing> {
        let units = self.units();
        let dy = curve.sell(0, z);
        let book = [self.ordinary[0] + z, self.ordinary[1] - dy];
        let mark = curve
            .geometry
            .spot_price_e18_prevalidated(ConcentratedCurvePoint {
                base_reserve: u128::from(book[0]) * ATOM,
                quote_reserve: u128::from(book[1]) * ATOM,
            })
            .unwrap();
        let debts = [
            self.market.base_hlp_vault.debt_principal,
            self.market.quote_hlp_vault.debt_principal,
        ];
        let mut tickets = [Ticket::default(); 2];
        let mut positions = self.position;
        let mut combined_in = z;
        let mut combined_out = dy;
        let mut released = 0;
        let mut needed = 0;
        for j in 0..2 {
            let dx_j = share(z, units[j], RESERVE);
            let dy_j = share(dy, units[j], RESERVE);
            combined_in += dx_j;
            combined_out += dy_j;
            let t = ticket(j, book, mark, units[j], debts[j], venue.leverage_fee_bps)?;
            positions[j][0] += i128::from(dx_j) + i128::from(t.cash[0]);
            positions[j][1] += i128::from(t.cash[1]) - i128::from(dy_j);
            released += t.cash[0].unsigned_abs();
            needed += t.cash[1].unsigned_abs();
            tickets[j] = t;
        }
        let external_base = share(released, venue.outside_bps, BPS);
        let external_quote = share(needed, venue.outside_bps, BPS);
        let external_profit = token_value(external_base, 0, mark).checked_sub(external_quote)?;
        assert!(external_profit.abs_diff(share(tickets[0].edge + tickets[1].edge, venue.outside_bps, BPS)) <= 2);
        let user_in = (combined_in + external_base).checked_sub(released)?;
        let user_out = (combined_out + external_quote).checked_sub(needed)?;
        Some(Clearing {
            book,
            positions,
            tickets,
            user_in,
            user_out,
            external_base,
            external_quote,
            external_profit,
            combined_in,
            combined_out,
        })
    }

    // Offline reference solve. The internal path re-sells the released
    // base through the same combined curve. It funds quote from the
    // resulting output. No marked surplus is added to the balances.
    fn clear(&self, net: u64, venue: Venue) -> Option<Clearing> {
        let curve = self.curve();
        let mut low = 0;
        let mut high = net;
        while self.endpoint(curve, high, venue)?.user_in <= net {
            low = high;
            high = high.checked_mul(2)?;
            if high > 16 * net {
                return None;
            }
        }
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if self.endpoint(curve, mid, venue)?.user_in <= net {
                low = mid;
            } else {
                high = mid;
            }
        }
        let result = self.endpoint(curve, low, venue)?;
        assert!(result.user_in <= net && net - result.user_in <= 32);
        Some(result)
    }

    fn execute_lev(&mut self, gross: u64, venue: Venue) -> std::result::Result<Execution, &'static str> {
        let mut path = self.clone();
        let mut e = Execution::default();
        let mut left = gross;
        let pricing = Policy {
            peak: venue.premium_bps,
            ..NORMAL
        };
        while left > 0 {
            let amount = left.min(venue.step);
            left -= amount;
            let weights = path.exposure_for(0, Directed).weights;
            let (base, premium) = path.charges(0, amount, pricing, path.units().iter().sum());
            let net = amount - base - premium;
            let before = path.curve();
            let q = path.clear(net, venue).ok_or("leverage")?;
            let dust = net - q.user_in;
            e.max_dust = e.max_dust.max(dust);
            path.ordinary = q.book;
            path.ordinary[0] += dust;
            path.position = q.positions;
            assert!(path.curve().scale + 8 * ATOM >= before.scale);
            assert!(
                path.position[0][1] <= 0 && path.position[1][0] >= 0,
                "residuals {:?}",
                path.position
            );
            let equity = path.joint_close(0).ok_or("joint")?.0;
            if !path.standalone_covered(0) {
                return Err("last_exit");
            }
            if path.held[1] < q.user_out {
                return Err("cash");
            }
            path.post_cash(0, amount - premium, base, q.user_out);
            if premium > 0 {
                let after = path.close_weights(0, equity);
                path.assign_premium(0, premium, [weights[0] + after[0], weights[1] + after[1]]);
            }
            if q.external_base > 0 {
                path.market.side_mut(Base).debit_reserve(q.external_base, true).unwrap();
                path.held[0] -= q.external_base;
            }
            if q.external_quote > 0 {
                path.market
                    .side_mut(Quote)
                    .credit_reserve(q.external_quote, true)
                    .unwrap();
                path.held[1] += q.external_quote;
            }
            let old_shares = path.units();
            let old_debts = [
                path.market.base_hlp_vault.debt_principal,
                path.market.quote_hlp_vault.debt_principal,
            ];
            path.install();
            for (j, t) in q.tickets.iter().enumerate() {
                let vault = [&path.market.base_hlp_vault, &path.market.quote_hlp_vault][j];
                // install() infers shares from the deposited leg. At low
                // prices one quote atom can represent many base debt atoms.
                // Bound the rounding in tokens, including unspent base dust.
                let target = old_shares[j].checked_add_signed(t.lp_delta).unwrap();
                let error = |i: usize| {
                    share(path.ordinary[i], vault.srlp_shares, RESERVE).abs_diff(share(q.book[i], target, RESERVE))
                };
                let drag = if j == 0 { share(dust, target, RESERVE) + 1 } else { 0 };
                assert!(error(j) <= path.ordinary[j].div_ceil(RESERVE) + 2 + drag);
                assert!(difference(vault.debt_principal, old_debts[j]).abs_diff(t.debt_delta) <= 1 + error(1 - j));
                e.lp_volume[j] += t.lp_delta.unsigned_abs();
                e.debt_volume[j] += t.debt_delta.unsigned_abs();
                if old_shares[j] != 0 {
                    e.max_deviation = e.max_deviation.max(t.ratio_ppm.abs_diff(500_000));
                }
            }
            e.profit += q.external_profit;
            e.net += net;
            e.output += q.user_out;
            e.premium += premium;
            e.external_base += q.external_base;
            e.external_quote += q.external_quote;
            e.recycled += q.combined_in - q.user_in;
            e.required_quote += q.combined_out - q.user_out;
        }
        *self = path;
        Ok(e)
    }
}
