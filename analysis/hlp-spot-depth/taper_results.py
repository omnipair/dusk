"""Reproduce the exposed-vault fee and loss taper study with Python 3.10+."""
import argparse
import csv
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
KEY = "curve base_deposit quote_deposit input_asset mode stop_bps trades".split()
ROUTE = KEY + (
    " net_input premium base_directed quote_directed base_principal quote_principal"
    " base_fee_input quote_fee_input converted_output srlp_fee spot ordinary_spot"
    " full_spot next_spot next_ordinary_spot base_active_bps quote_active_bps"
    " exit_order_atoms conversion_order_atoms"
).split()
STOP = KEY + "reason prior_base_close prior_quote_close".split()
FINE = (
    "base_deposit quote_deposit input_asset ordinary_move actual_move finer_ordinary_move finer_actual_move"
    " base_recovered quote_recovered finer_base_recovered finer_quote_recovered"
    " trader_out finer_out premium finer_premium matched_input crossing_premium"
).split()


def depth(ordinary, actual):
    return f"{100 * (ordinary / actual - 1):.6f}"


def measure(row):
    gross = D(row["trades"]) * 25_000
    row["gross_input"] = gross
    row["mean_fee_bps"] = f'{10_000 * (gross - D(row["net_input"])) / gross:.6f}'
    spot, plain, full, probe, ordinary = (D(row[k]) for k in
        ("spot", "ordinary_spot", "full_spot", "next_spot", "next_ordinary_spot"))
    row["next_extra_depth_pct"] = depth(ordinary - spot, probe - spot)
    row["spot_benefit_pct"] = f"{100 * (spot - plain) / (full - plain):.6f}"
    for asset in ("base", "quote"):
        deposit = D(row[asset + "_deposit"])
        fee = D(row[asset + "_fee_input" if asset == row["input_asset"] else "converted_output"])
        recovered = D(row[asset + "_principal"]) + fee
        row[asset + "_fee_target"] = fee
        row[asset + "_recovered"] = recovered
        row[asset + "_net_loss"] = deposit - recovered
        row[asset + "_net_loss_pct"] = f"{100 * (deposit - recovered) / deposit:.6f}" if deposit else ""


def decode(log, marker, fields, count):
    for line in log.splitlines():
        if marker + "," not in line:
            continue
        row = dict(zip(fields, line.split(marker + ",", 1)[1].split(","), strict=True))
        row["input_asset"] = ("base", "quote")[int(row["input_asset"])]
        for key in fields[count:]:
            if key == "reason" or key.endswith(("_atoms", "_bps")):
                continue
            scale = 18 if key.endswith(("spot", "_move")) else 6
            row[key] = format(D(row[key]).scaleb(-scale), "f")
        if marker == "ROUTE":
            measure(row)
        elif marker == "REFINE":
            for prefix in ("", "finer_"):
                row[prefix + "next_extra_depth_pct"] = depth(
                    D(row[prefix + "ordinary_move"]), D(row[prefix + "actual_move"]))
        yield row


def export(log, check):
    for marker, name, fields, keys, expected in [
        ("ROUTE", "recovery", ROUTE, 7, 856),
        ("LIMITED", "stops", STOP, 7, 8),
        ("REFINE", "sensitivity", FINE, 3, 12),
    ]:
        rows = list(decode(log, marker, fields, keys))
        if len(rows) != expected or len({tuple(r[k] for k in fields[:keys]) for r in rows}) != expected:
            raise ValueError(f"Expected {expected} distinct {name} cases")
        buf = StringIO()
        writer = csv.DictWriter(buf, list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
        dest = HERE / f"taper-{name}.csv"
        if check:
            if dest.read_text(encoding="utf-8") != buf.getvalue():
                raise ValueError(f"Results differ from {dest.name}")
        else:
            dest.write_bytes(buf.getvalue().encode())
        print(dest.name, len(rows), "rows")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Compare instead of overwriting the tables")
    parser.add_argument("--log", type=Path, help="Previously captured Rust test output")
    args = parser.parse_args()
    if args.log:
        log = args.log.read_text(encoding="utf-8")
    else:
        log = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib", "spot_depth::inventory::incremental::taper::",
             "--", "--skip", "taper::leverage_amm::", "--skip", "taper::ownership_hedge::",
             "--skip", "taper::hybrid_lag::", "--skip", "taper::historical_hlp::",
             "--nocapture", "--test-threads=1"], cwd=HERE.parents[1], text=True,
        )
    if "test result: ok. 2 passed" not in log:
        raise ValueError("Expected both focused tests to pass")
    export(log, args.check)
