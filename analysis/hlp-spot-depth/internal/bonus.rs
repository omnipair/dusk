// Injected only into a disposable copy of SwapRequest::prepare.
// One-shot experiment on the test's par CPMM, both tokens six decimals.
// The remaining output-vault allowance comes from the test, not fee revenue.
let demo_budget = super::STUDY_BUDGET.with(|v| v.take());
let mut demo_bonus = 0_u64;
if let Some(remaining) = demo_budget {
    assert_eq!(cash_policy, SwapCashPolicy::Spot);
    assert_eq!(concentrated.recovery.bonus_output, 0);
    assert_eq!(market.amm.frozen_hlp_mask, 0);
    assert!(market.curve_parameters()?.is_cpmm());
    let r = integrated_start.ordinary_base / 1_000_000;
    assert_eq!(integrated_start.ordinary_quote, r * 1_000_000);
    assert_eq!(r, 1_000_000_000_000);
    let base_out = self.asset_in == MarketAsset::Quote;
    let equity = if base_out {
        integrated_start.base_hlp_equity
    } else {
        integrated_start.quote_hlp_equity
    } / 1_000_000;
    let g = u128::from(self.reserve_credit);
    let x = u128::from(concentrated.fee.amount_in_for_quote);
    let deeper = (r + equity) * x / (r + equity + x);
    let ceiling = (g - x) * r * r / ((r + g) * (r + g));
    demo_bonus = deeper.saturating_sub(u128::from(concentrated.amount_out))
        .min(ceiling).min(u128::from(remaining)) as u64;
    if demo_bonus > 0 {
        crate::transitions::liquidity::apply_hlp_recovery_bonus(
            integrated_start, &mut concentrated.integrated, base_out, u128::from(demo_bonus) * 1_000_000,
        )?;
        concentrated.amount_out += demo_bonus;
        concentrated.gross_amount_out += demo_bonus;
        concentrated.fee.gross_amount_out = concentrated.gross_amount_out;
        // Current settlement subtracts this field to isolate curve output
        // from the bonus before certifying the rounding carry. Scratch only.
        // A release would distinguish execution support from actual recovery.
        concentrated.recovery.bonus_output = demo_bonus;
        concentrated.recovery.target_asset = self.asset_in.opposite().code();
    }
}
