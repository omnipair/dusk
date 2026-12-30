"""Reproduce the two-vault leverage AMM study with Python 3.10+."""
import argparse
import csv
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
KEY = (
    "curve base_deposit quote_deposit external_bps leverage_fee_bps premium_cap_bps"
    " step_size price_target_bps trades"
).split()
FIELDS = KEY + (
    " gross_input net_input trader_output premium external_base_out external_quote_in"
    " recycled_base internal_quote arb_edge_quote max_debt_fraction_error_ppm max_dust_atoms"
    " base_principal quote_principal base_fee_input quote_fee_input converted_quote srlp_fee"
    " spot ordinary_spot full_spot next_spot next_ordinary_spot next_25k_spot next_25k_ordinary_spot"
    " base_lp quote_lp base_lp_turnover quote_lp_turnover base_vault_quote_debt_turnover"
    " quote_vault_base_debt_turnover base_vault_quote_residual quote_vault_base_residual"
    " base_nav quote_nav exit_order_atoms"
).split()


def decode(line):
    row = dict(zip(FIELDS, line.split("LEV,", 1)[1].strip().split(","), strict=True))
    for k in FIELDS[len(KEY):]:
        if k.endswith(("_atoms", "_ppm")):
            continue
        row[k] = format(D(row[k]).scaleb(-18 if k.endswith("spot") else -6), "f")
    gross = D(row["gross_input"])
    row["mean_fee_bps"] = f'{10_000 * (gross - D(row["net_input"])) / gross:.6f}'
    spot, plain, full = (D(row[k]) for k in ("spot", "ordinary_spot", "full_spot"))
    row["spot_benefit_pct"] = f"{100 * (spot - plain) / (full - plain):.6f}"
    for probe in ("next", "next_25k"):
        move = spot - D(row[probe + "_spot"])
        reference = spot - D(row[probe + "_ordinary_spot"])
        row[probe + "_extra_depth_pct"] = f"{100 * (reference / move - 1):.6f}"
    for asset, fee in (("base", "base_fee_input"), ("quote", "converted_quote")):
        deposit = D(row[asset + "_deposit"])
        principal = D(row[asset + "_principal"])
        recovered = principal + D(row[fee])
        row[asset + "_close_cost"] = D(row[asset + "_nav"]) - principal
        row[asset + "_recovered"] = recovered
        row[asset + "_net_loss"] = deposit - recovered
        row[asset + "_net_loss_pct"] = f"{100 * (deposit - recovered) / deposit:.6f}" if deposit else ""
    return row


def export(log, check):
    if "test result: ok. 3 passed" not in log:
        raise ValueError("Expected the three focused Rust tests to pass")
    rows = [decode(line) for line in log.splitlines() if "LEV," in line]
    expected = 2 * 6 * 3 * 2 * 6 + 3 * 4 + 2 * 4 * 6
    if len(rows) != expected or len({tuple(row[k] for k in KEY) for row in rows}) != expected:
        raise ValueError(f"Expected {expected} distinct checkpoints")
    buf = StringIO()
    writer = csv.DictWriter(buf, list(rows[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    dest = HERE / "leverage-amm.csv"
    if check:
        if dest.read_text(encoding="utf-8") != buf.getvalue():
            raise ValueError(f"Results differ from {dest.name}")
    else:
        dest.write_bytes(buf.getvalue().encode())
    print(dest.name, len(rows), "rows")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Compare with the saved table")
    parser.add_argument("--log", type=Path, help="Existing focused Rust test output")
    args = parser.parse_args()
    if args.log:
        log = args.log.read_text(encoding="utf-8")
    else:
        log = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib",
             "spot_depth::inventory::incremental::taper::leverage_amm::",
             "--", "--nocapture", "--test-threads=1"], cwd=HERE.parents[1], text=True,
        )
    export(log, args.check)
