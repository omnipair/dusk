"""Reproduce Dusk's delayed arbitrage and inventory study with Python 3.10+."""
import argparse
import csv
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
KEY = (
    "base_deposit quote_deposit customer_bps arb_interval arb_capacity premium_cap_bps"
    " fade_stop_bps inventory_fade_bps trim_bps phase"
).split()
FIELDS = KEY + (
    " gross_input net_input trader_output premium base_premium quote_premium matched_base matched_quote"
    " arb_base arb_quote peak_open_base max_premium_bps base_owed_quote quote_held_base base_active_bps"
    " quote_active_bps base_principal quote_principal base_fee_input quote_fee_input converted_quote srlp_fee"
    " spot ordinary_spot full_spot next_spot next_ordinary_spot next_crossed_spot"
    " next_5k_spot next_5k_ordinary_spot next_5k_crossed_spot exit_order_atoms internal_base ordinary_base_in"
).split()


def difference(reference, actual):
    return f"{100 * (reference / actual - 1):.6f}"


def measure(row):
    for k in FIELDS[len(KEY):]:
        if not k.endswith(("_atoms", "_bps")):
            row[k] = format(D(row[k]).scaleb(-18 if k.endswith("spot") else -6), "f")
    gross = D(row["gross_input"])
    net = D(row["net_input"])
    ordinary = D(row["ordinary_base_in"])
    row["mean_fee_bps"] = f"{10_000 * (gross - net) / gross:.6f}"
    row["run_vs_ordinary_pct"] = difference(net, ordinary)
    row["run_vs_crossed_pct"] = difference(net - D(row["matched_base"]), ordinary)
    spot, plain, full = (D(row[k]) for k in ("spot", "ordinary_spot", "full_spot"))
    row["spot_benefit_pct"] = f"{100 * (spot - plain) / (full - plain):.6f}"
    for probe in ("next", "next_5k"):
        end = D(row[probe + "_spot"])
        for basis in ("ordinary", "crossed"):
            reference = spot - D(row[f"{probe}_{basis}_spot"])
            row[f"{probe}_vs_{basis}_pct"] = difference(reference, spot - end) if end else ""
    for asset, fee in (("base", "base_fee_input"), ("quote", "converted_quote")):
        deposit = D(row[asset + "_deposit"])
        principal = D(row[asset + "_principal"])
        recovered = principal + D(row[fee])
        row[asset + "_gross_loss_pct"] = f"{100 * (deposit - principal) / deposit:.6f}"
        row[asset + "_recovered"] = recovered
        row[asset + "_net_loss"] = deposit - recovered
        row[asset + "_net_loss_pct"] = f"{100 * (deposit - recovered) / deposit:.6f}"
    if D(row["base_premium"]) + D(row["quote_premium"]) != D(row["premium"]):
        raise ValueError("Inventory fee allocation differs from total")
    if D(row["srlp_fee"]) + D("0.000001") < D("0.003") * gross:
        raise ValueError("Ordinary fee floor missed")


def export(log, check):
    if "test result: ok. 3 passed" not in log:
        raise ValueError("Expected all three focused tests to pass")
    for marker, path, fields, expected in (
        ("LAG,", "hybrid-lag.csv", FIELDS, 942),
        ("BLOCKED,", "hybrid-lag-stops.csv", KEY + ["attempted_gross_input", "reason"], 5),
    ):
        rows = []
        for line in log.splitlines():
            if marker not in line:
                continue
            row = dict(zip(fields, line.split(marker, 1)[1].strip().split(","), strict=True))
            if marker == "LAG,":
                measure(row)
            rows.append(row)
        keys = fields[:len(KEY) + 1]
        if len(rows) != expected or len({tuple(row[k] for k in keys) for row in rows}) != expected:
            raise ValueError(f"Expected {expected} distinct rows for {path}")
        buf = StringIO()
        writer = csv.DictWriter(buf, list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
        dest = HERE / path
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
             "spot_depth::inventory::incremental::taper::hybrid_lag::",
             "--", "--nocapture", "--test-threads=1"], cwd=HERE.parents[1], text=True,
        )
    export(log, args.check)
