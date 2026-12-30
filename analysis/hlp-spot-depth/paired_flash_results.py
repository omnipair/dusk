"""Export the two-vault flash simulation and compare with the no-buyer replay."""
import argparse
import csv
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

from historical_results import validate_fixture

HERE = Path(__file__).resolve().parent
BASE = "market spot_only base_deposit quote_deposit trigger_bps".split()
KEY = BASE + ["wait_s", "cap_bps", "allow_rounding_bid"]
AMOUNTS = (
    "sold_base sold_quote paid_base paid_quote gross_base gross_quote srlp_base_fees srlp_quote_fees"
    " net matched premium peak_skew"
).split()
FIELDS = BASE + (
    " wait_s cap_bps events fills ineligible no_bid sr_blocked sum_discount_bps"
).split() + AMOUNTS + (
    " extra_depth_pct including_matches_pct probe_side next_extra_depth_pct base_principal quote_principal"
    " base_net_loss_pct quote_net_loss_pct worst_base_pct worst_quote_pct exit_order_atoms"
    " allow_rounding_bid requoted improved_fills max_rejected_shortfall_nad"
).split()


def key(row, fields):
    return tuple(row[k] for k in fields)


def export(log, check):
    if "test result: ok. 2 passed" not in log:
        raise ValueError("Expected both paired tests to pass")
    with (HERE / "historical.csv").open(encoding="utf-8", newline="") as stream:
        baseline = {key(r, BASE): r for r in csv.DictReader(stream)
                    if r["opening_multiple"] == "1" and r["buyer_wait_s"] == "none"}
    rows = []
    for line in log.splitlines():
        if "PAIR," not in line:
            continue
        r = dict(zip(FIELDS, line.split("PAIR,", 1)[1].strip().split(","), strict=True))
        ref = baseline[key(r, BASE)]
        for field in AMOUNTS + ["base_principal", "quote_principal"]:
            r[field] = format(D(r[field]).scaleb(-6), "f")
        if any(r[k] != ref[k] for k in ("events", "gross_base", "gross_quote")):
            raise ValueError("Unmatched orders")
        fills = int(r["fills"])
        if sum(int(r[k]) for k in ("fills", "sr_blocked", "no_bid", "ineligible")) >= int(r["events"]):
            raise ValueError("Unexpected buyer opportunity")
        if not 0 <= int(r["improved_fills"]) <= min(fills, int(r["requoted"])):
            raise ValueError("Invalid requote")
        for a in ("base", "quote"):
            if D(r[f"srlp_{a}_fees"]) + D("0.000001") < D(r[f"gross_{a}"]) * D("0.003"):
                raise ValueError("Ordinary fee floor missed")
            if (D(r[f"sold_{a}"]) > 0) != (D(r["paid_quote" if a == "base" else "paid_base"]) > 0):
                raise ValueError("Missing buyer transfer")
        if int(r["sum_discount_bps"]) > fills * int(r["cap_bps"]):
            raise ValueError("Discount exceeded cap")
        r["avg_discount_bps"] = f'{D(r["sum_discount_bps"]) / fills:.4f}' if fills else ""
        for metric in ("extra_depth_pct", "next_extra_depth_pct", "base_net_loss_pct", "quote_net_loss_pct"):
            r[metric.removesuffix("_pct") + "_change_pp"] = f"{D(r[metric]) - D(ref[metric]):.6f}"
        if r["cap_bps"] == "0" and (fills or any(r[k] != ref[k] for k in r.keys() & ref.keys())):
            raise ValueError("Zero incentive control differs from historical baseline")
        rows.append(r)
    if len(rows) != 159 or len({key(r, KEY) for r in rows}) != len(rows):
        raise ValueError("Expected 159 distinct runs")
    buf = StringIO()
    writer = csv.DictWriter(buf, list(rows[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    path = HERE / "paired-flash.csv"
    if check:
        if path.read_text(encoding="utf-8") != buf.getvalue():
            raise ValueError("Paired flash results changed")
    else:
        path.write_bytes(buf.getvalue().encode())
    print(len(rows), "paths")
    for k in ["events", "fills", "sr_blocked", "improved_fills"]:
        print(k, sum(int(r[k]) for r in rows))
    for k in ["max_rejected_shortfall_nad", "exit_order_atoms"]:
        print(k, max(int(r[k]) for r in rows))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    validate_fixture()
    if args.log:
        text = args.log.read_text(encoding="utf-8")
    else:
        text = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib",
             "spot_depth::inventory::incremental::taper::historical_hlp::paired_flash::",
             "--", "--skip", "paired_flash::external_only::", "--nocapture", "--test-threads=1"],
            cwd=HERE.parents[1], text=True,
        )
    export(text, args.check)
