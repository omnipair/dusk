"""Prepare an isolated Cargo workspace for matched S-3 observations.

The sole change in the copy is to the existing tests/formal/hlp.rs recorder.
The four original captures must match byte for byte after the run.
"""
from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parents[1]
TEST = Path("programs/dusk/src/tests/formal/hlp.rs")
PRE = r'''
        // Capture the pricing reference and eligible supply from this very swap.
        let observed_start = after.current_concentrated_spot_price_e18().unwrap().unwrap();
        let observed_ema = [after.risk.base_price_ema_e18, after.risk.quote_price_ema_e18];
        let observed_charge = prepared.quote.settlement_rounding;
        let observed_fee = prepared.quote.fee.reserve_credit;
        let observed_eligible = prepared.interest_eligibility;
        let observed_junior = &after.side(request.asset_in).fees.junior;
        let observed_senior = observed_eligible.srlp_supply - observed_junior.reserve_shares;
        let observed_bps = if observed_junior.initialized {observed_junior.income_share_bps} else {0};
        let observed_rate = after.config.swap_fee_bps;
        let old_fee_index = after.side(request.asset_in).fees.swap_fee_growth_index_q64;
'''
POST = r'''
        {
            let folder = std::env::var("DUSK_VECTOR_DIR").unwrap();
            let mut observations = std::fs::OpenOptions::new().create(true).append(true)
                .open(format!("{folder}/s3.tsv")).unwrap();
            writeln!(observations, "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
                v.row, side, request.reserve_credit, observed_fee, observed_start,
                observed_ema[0], observed_ema[1], observed_rate, observed_bps, observed_senior,
                observed_eligible.base_hlp_srlp_shares, observed_eligible.quote_hlp_srlp_shares,
                observed_charge.base_vault, observed_charge.quote_vault,
                vaults[0].srlp_shares, vaults[1].srlp_shares, market.amm.frozen_hlp_mask).unwrap();
            for (i, now) in [after.base_hlp_vault, after.quote_hlp_vault].iter().enumerate() {
                let waiting = |v: &crate::state::HlpVault| if side == 0 {
                    v.unallocated_base_swap_fee_amount
                } else { v.unallocated_quote_swap_fee_amount };
                let fields = |v: &crate::state::HlpVault| if side == 0 {
                    (v.base_swap_fee_growth_index_q64, v.base_swap_fee_growth_remainder_scaled,
                     v.base_swap_fee_remainder_q64, v.base_swap_fee_checkpoint_q64)
                } else {
                    (v.quote_swap_fee_growth_index_q64, v.quote_swap_fee_growth_remainder_scaled,
                     v.quote_swap_fee_remainder_q64, v.quote_swap_fee_checkpoint_q64)
                };
                let (g, c, r, cp) = fields(&vaults[i]);
                let (ng, nc, nr, ncp) = fields(now);
                writeln!(observations, "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {}", i, vaults[i].hlp_supply,
                    waiting(&vaults[i]), waiting(now), g,c,r,cp, ng,nc,nr,ncp, old_fee_index,
                    after.side(request.asset_in).fees.swap_fee_growth_index_q64, now.hlp_supply).unwrap();
            }
        }
'''


def prepare(dest):
    dest.mkdir(parents=True, exist_ok=False)
    for path in ("Cargo.toml", "Cargo.lock"):
        shutil.copy2(ROOT/path, dest/path)
    for path in ("programs", "tests/fixtures", "analysis/op-gamm-implementation-2026-10-30"):
        shutil.copytree(ROOT/path, dest/path, ignore=shutil.ignore_patterns("target", ".git", "node_modules"))
    text = (ROOT/TEST).read_text(encoding="utf8")
    before = "        let Ok(settled) = prepared.finalize_state"
    after = '        v.line("settled", &input, || Ok(rebuild_outputs(&plan)));'
    if text.count(before) != 1 or text.count(after) != 1:
        raise ValueError("recorder changed")
    (dest/TEST).write_text(text.replace(before, PRE+before).replace(after, after+POST), encoding="utf8")


if __name__ == "__main__":
    prepare(Path(sys.argv[1]))
