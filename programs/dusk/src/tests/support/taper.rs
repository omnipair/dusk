// Fixed-cohort experiments. The standard share-based fee and exposure
// premium are distinct liabilities in the same input-token fee custody.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExposurePolicy {
    Shared,
    Directed,
    Fade { stop_bps: u64, runoff: bool },
    Marked { stop_bps: u64 },
    Waiting,
}

impl ExposurePolicy {
    fn runoff(self) -> bool {
        matches!(self, Self::Fade { runoff: true, .. })
    }

    // Participation follows principal. Fee claims are separately
    // withdrawable and cannot back it.
    fn fraction(self, deposit: u64, close: u64) -> u64 {
        if deposit == 0 || self == Self::Waiting {
            return 0;
        }
        let (Self::Fade { stop_bps, .. } | Self::Marked { stop_bps }) = self else {
            return BPS;
        };
        let start = 100;
        assert!(stop_bps > start);
        let loss =
            u64::try_from((u128::from(deposit.saturating_sub(close)) * u128::from(BPS)).div_ceil(u128::from(deposit)))
                .unwrap();
        share(BPS, stop_bps.saturating_sub(loss.max(start)), stop_bps - start)
    }
}

struct Exposure {
    units: [u64; 2],
    weights: [u64; 2],
}

impl Inventory {
    // Both legs in the same input token at executable size. For a base
    // sale, the base vault must spend base to cover a quote deficit, and
    // the quote vault must sell its excess base. The joint execution
    // price includes the slippage from covering both together.
    fn close_weights(&self, i: usize, equity: [u64; 2]) -> [u64; 2] {
        let mut result = [0; 2];
        result[i] = atoms(self.position[i][i]) - equity[i];
        result[1 - i] = atoms(self.position[1 - i][i]);
        result
    }

    // A marked position remains open. Neither leg is executable at the
    // marginal price without a counterparty.
    fn risk_equity(&self, d: usize, route: ExposurePolicy) -> Option<[u64; 2]> {
        if matches!(route, ExposurePolicy::Marked { .. } | ExposurePolicy::Waiting) {
            Some([u64::try_from(self.nav(0)).ok()?, u64::try_from(self.nav(1)).ok()?])
        } else {
            Some(self.joint_close(d)?.0)
        }
    }

    fn exposure_for(&self, i: usize, route: ExposurePolicy) -> Exposure {
        let mut units = self.units();
        if route == ExposurePolicy::Shared {
            return Exposure { units, weights: [0; 2] };
        }
        let d = if self.skew(i) >= 0 { i } else { 1 - i };
        let equity = self.risk_equity(d, route).expect("previous equity must be covered");
        for j in 0..2 {
            units[j] = share(units[j], route.fraction(self.receipts[j], equity[j]), BPS);
        }
        // An order crossing through flat is charged only on its new risk.
        let weights = if d == i { self.close_weights(i, equity) } else { [0; 2] };
        Exposure { units, weights }
    }

    // Credit only the exposed hLP cohorts, after the ordinary fee
    // checkpoint. Leave new premium in the vault's waiting balance until
    // its next-slot publication. Never change cash reserves or LP index.
    fn assign_premium(&mut self, i: usize, amount: u64, weights: [u64; 2]) -> [u64; 2] {
        let total = weights[0] + weights[1];
        assert!(total > 0);
        let larger = usize::from(weights[1] > weights[0]);
        let mut split = weights.map(|w| share(amount, w, total));
        split[larger] += amount - split[0] - split[1];
        assert_eq!(split[0] + split[1], amount);
        let m = &mut self.market;
        let ledger = &mut m.side_mut(ASSETS[i]).fees;
        ledger.swap_fee_custody_balance = ledger.swap_fee_custody_balance.checked_add(amount).unwrap();
        ledger.swap_fee_liability = ledger.swap_fee_liability.checked_add(amount).unwrap();
        ledger.assert_backed().unwrap();
        self.held[i] = self.held[i].checked_add(amount).unwrap();
        for (j, vault) in [&mut m.base_hlp_vault, &mut m.quote_hlp_vault].into_iter().enumerate() {
            if split[j] == 0 {
                continue;
            }
            assert!(weights[j] > 0 && vault.hlp_supply > 0 && vault.fee_slot == SLOT);
            let due = if i == 0 {
                &mut vault.unallocated_base_swap_fee_amount
            } else {
                &mut vault.unallocated_quote_swap_fee_amount
            };
            *due = due.checked_add(split[j]).unwrap();
        }
        split
    }
}
