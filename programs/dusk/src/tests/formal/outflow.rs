use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::outflow -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn outflow() {
    let mut v = Vectors::new("outflow");
    let half_lives = [OUTFLOW_FLOOR_FALL_HALF_LIFE_MS, OUTFLOW_FLOOR_RISE_HALF_LIFE_MS];
    for _ in 0..4_000 * v.scale {
        let slots = v.small(32);
        let half_life = v.pick(&half_lives);
        vector!(v, "breaker_decay", [slots * TARGET_MS_PER_SLOT, half_life],
            decay_nad(7, 7 + slots, half_life) => kept => [kept]);
    }
    let kinds = [OutflowKind::Borrow, OutflowKind::Payout, OutflowKind::Outflow];
    for _ in 0..300 * v.scale {
        // One market through many instructions: every meter and floor is compared after each.
        let mut market = Market::current_layout();
        let share = v.rng.gen_range(10..=10_000);
        market.outflow.cap_bps = v.pick(&[DEFAULT_OUTFLOW_CAP_BPS, 300, share]);
        let mut vaults: [[u64; 3]; 2] = std::array::from_fn(|_| std::array::from_fn(|_| v.small(48)));
        let mut slot = v.rng.gen_range(1..1_000_000);
        for _ in 0..20 {
            if v.rng.gen_ratio(1, 8) {
                let cap = v.small(44);
                market.outflow.sides[v.rng.gen_range(0..2)].operator_cap = cap;
            }
            let (short, long) = (v.rng.gen_range(0..=3_000), v.rng.gen_range(0..=3_000_000));
            slot += v.pick(&[0, 1, short, short, long]);
            let kind = v.pick(&kinds);
            let start = *market.outflow;
            let before = vaults;
            let mut after = vaults;
            for amount in after.iter_mut().flatten() {
                let out = v.near(u128::from(*amount) / 40, 3.0) as u64;
                let into = v.small(46);
                *amount = v.pick(&[*amount, *amount, amount.saturating_sub(out), *amount + into]);
            }
            let accepted = {
                let mut probe = market.clone();
                probe
                    .commit_outflows(&balances(before), &balances(after), kind, slot)
                    .is_ok()
            };
            for side in 0..2 {
                for meter in 0..2 {
                    let old = start.sides[side].meters[meter];
                    let watched = |vaults: &[[u64; 3]; 2]| -> i128 {
                        let sum = i128::from(vaults[side][0]) + i128::from(vaults[side][2]);
                        sum + if meter == OUTFLOW_CUSTODY_METER {
                            i128::from(vaults[side][1])
                        } else {
                            0
                        }
                    };
                    let stood = watched(&start.sides.map(|side| side.observed));
                    let out = (watched(&before) - watched(&after)).max(0);
                    let input = [
                        i128::from(start.last_slot),
                        slot.into(),
                        old.level_nad as i128,
                        old.floor_nad as i128,
                        old.floor_init_slot.into(),
                        stood,
                        start.cap_bps.into(),
                        start.sides[side].operator_cap.into(),
                        i128::from(kind != OutflowKind::Outflow),
                        out,
                    ];
                    v.line("breaker", &input, || {
                        let mut probe = market.clone();
                        let risk = &probe.hlp_funding_limit.risk;
                        probe.outflow.advance(slot, risk)?;
                        let rested = probe.outflow.sides[side].meters[meter];
                        let state = &probe.outflow;
                        let room = [
                            state.cap_nad(meter, side, risk),
                            state.limit_nad(meter, side, kind, risk),
                            probe.outflow_available(slot, start.cap_bps, kind)?[side][meter].into(),
                        ];
                        // This meter alone: the lending vault moves only the custody meter, and
                        // for the cash meter the custody meter gets room for anything.
                        let mut only = [[Some(0_u64); 3]; 2];
                        let vault = if meter == OUTFLOW_CUSTODY_METER { 1 } else { 0 };
                        let (mut first, mut last) = (CustodyBalances::default(), CustodyBalances::default());
                        last.amounts = only;
                        only[side][vault] = Some(out as u64);
                        first.amounts = only;
                        let mut metered = market.clone();
                        if meter == OUTFLOW_CASH_METER {
                            let state = &mut metered.outflow.sides[side];
                            state.observed[OUTFLOW_COLLATERAL_VAULT] = u64::MAX / 2;
                            let floor_nad = u128::from(u64::MAX / 2) * NAD_U128;
                            state.meters[OUTFLOW_CUSTODY_METER] = crate::state::OutflowMeter {
                                level_nad: 0,
                                floor_nad,
                                floor_init_slot: 1,
                            };
                        }
                        let passes = metered.commit_outflows(&first, &last, kind, slot).is_ok();
                        let mut fields = vec![rested.level_nad, rested.floor_nad, rested.floor_init_slot.into()];
                        fields.extend(room);
                        fields.push(passes.into());
                        Ok(fields.iter().map(ToString::to_string).collect())
                    });
                }
            }
            if accepted {
                market
                    .commit_outflows(&balances(before), &balances(after), kind, slot)
                    .unwrap();
                vaults = after;
            }
        }
    }
}
