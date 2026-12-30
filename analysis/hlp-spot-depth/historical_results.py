"""Verify the recorded market sample and export the native test results. Python 3.10+."""
import argparse
import csv
from collections import Counter
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
TAPE = HERE.parents[1] / "programs/dusk/src/tests/support/historical_swaps.csv"
KEY = "market spot_only opening_multiple base_deposit quote_deposit trigger_bps buyer_wait_s".split()
FIELDS = KEY + (
    " events completed status gross_base gross_quote net matched sold_back premium outside_fills"
    " extra_depth_pct including_matches_pct base_principal quote_principal"
    " base_net_loss_pct quote_net_loss_pct worst_base_pct worst_quote_pct"
    " exit_order_atoms probe_side next_extra_depth_pct srlp_base_fees srlp_quote_fees"
).split()
AMOUNTS = "gross_base gross_quote net matched sold_back premium base_principal quote_principal srlp_base_fees srlp_quote_fees"


def validate_fixture():
    with TAPE.open(encoding="utf-8", newline="") as stream:
        events = list(csv.DictReader(stream))
    expected = {"GWrm": 148, "Bruf": 87, "HyDX": 1}
    if Counter(e["market"][:4] for e in events) != expected:
        raise ValueError("Unexpected market sample")
    for field in ("slot", "signature"):
        if len(set(e[field] for e in events)) != len(events):
            raise ValueError("Expected unique " + field)
    counts = [sum(int(e[k]) > 0 for e in events) for k in ("gap", "matched", "bonus")]
    if counts != [77, 0, 0]:
        raise ValueError("Unexpected recovery counts")
    print(len(events), "swap events,", sum(e["origin"] == "Spot" for e in events), "spot")


def export(log, check):
    if "test result: ok. 3 passed" not in log:
        raise ValueError("Expected all three historical tests")
    data = []
    for line in log.splitlines():
        if "TAPE," not in line:
            continue
        row = dict(zip(FIELDS, line.split("TAPE,", 1)[1].strip().split(","), strict=True))
        for k in AMOUNTS.split():
            row[k] = format(D(row[k]).scaleb(-6), "f")
        if row["events"] != row["completed"] or row["status"] != "complete":
            raise ValueError(f"Incomplete case: {row}")
        for token in ("base", "quote"):
            if D(row[f"srlp_{token}_fees"]) + D("0.000001") < D(row[f"gross_{token}"]) * D("0.003"):
                raise ValueError("Ordinary fee floor missed")
            principal = D(row[f"{token}_principal"])
            deposit = D(row[f"{token}_deposit"])
            row[f"{token}_gross_loss_pct"] = f"{100 * (1 - principal / deposit):.6f}"
        if D(row["matched"]) > D(row["net"]) or int(row["exit_order_atoms"]) > 16:
            raise ValueError("Invalid matched flow or redemption")
        if row["buyer_wait_s"] == "none" and int(row["outside_fills"]):
            raise ValueError("Unexpected external transfer")
        if not all(D(row[k]).is_finite() for k in row if k.endswith("_pct")):
            raise ValueError("Nonfinite result")
        data.append(row)
    keys = {tuple(row[k] for k in KEY) for row in data}
    if len(keys) != 119 or len(data) != len(keys):
        raise ValueError("Expected 119 distinct paths")
    buf = StringIO()
    writer = csv.DictWriter(buf, list(data[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(data)
    path = HERE / "historical.csv"
    if check:
        if path.read_text(encoding="utf-8") != buf.getvalue():
            raise ValueError("Historical results changed")
    else:
        path.write_bytes(buf.getvalue().encode())
    print(path.name, len(data), "rows,", sum(int(row["completed"]) for row in data), "exit checkpoints")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, help="Previously captured Rust test output")
    parser.add_argument("--check", action="store_true", help="Compare instead of overwriting the table")
    args = parser.parse_args()
    validate_fixture()
    if args.log:
        log = args.log.read_text(encoding="utf-8")
    else:
        log = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib",
             "spot_depth::inventory::incremental::taper::historical_hlp::",
             "--", "--skip", "historical_hlp::paired_flash::", "--nocapture", "--test-threads=1"],
            cwd=HERE.parents[1], text=True,
        )
    export(log, args.check)
