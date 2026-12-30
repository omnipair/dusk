"""Export the external-only historical replay. Requires Python 3.10+."""
import argparse
import csv
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

from historical_results import validate_fixture

HERE = Path(__file__).resolve().parent
KEY = "market spot_only base_deposit quote_deposit valuation cap_bps wait_s edge_bps periodic".split()
FIELDS = KEY + (
    " events gross_base gross_quote srlp_base_fees srlp_quote_fees net matched premium crossings"
    " fills no_bid sr_blocked ineligible payment_base payment_quote extra_depth_pct including_matches_pct"
    " probe_side next_extra_depth_pct base_active_bps quote_active_bps base_mark quote_mark"
    " base_vault_quote_position quote_vault_base_position base_vault_base_fees base_vault_quote_fees"
    " quote_vault_base_fees quote_vault_quote_fees base_net_loss_pct quote_net_loss_pct"
    " worst_base_pct worst_quote_pct peak_base_exposure peak_quote_exposure immediate_exits"
).split()
for horizon in ["now", "1h", "6h"]:
    FIELDS += [horizon + k for k in ("_status", "_base_loss_pct", "_quote_loss_pct")]
AMOUNTS = FIELDS[10:17] + FIELDS[22:24] + FIELDS[30:38] + FIELDS[42:44]
QUEUE = "market cap_bps periodic request_slot outcome later_orders observed_ms base_loss_pct quote_loss_pct".split()


def read_rows(log, marker, fields):
    return [dict(zip(fields, line.split(marker, 1)[1].strip().split(","), strict=True))
            for line in log.splitlines() if marker in line]


def compare_controls(rows):
    fields = "market spot_only base_deposit quote_deposit cap_bps wait_s".split()

    def key(r):
        return tuple(r[k] for k in fields)

    with (HERE / "paired-flash.csv").open(newline="", encoding="utf-8") as stream:
        control = {key(r): r for r in csv.DictReader(stream) if r["trigger_bps"] == "0"}
    seen = set()
    for r in rows:
        k = key(r)
        if r["valuation"] != "close" or r["periodic"] == "true" or r["edge_bps"] != "1" or k not in control:
            continue
        for col in ("events", "gross_base", "gross_quote", "net", "matched", "premium", "fills",
                    "extra_depth_pct", "including_matches_pct", "next_extra_depth_pct"):
            if r[col] != control[k][col]:
                raise ValueError(f"Old trading path changed at {k} / {col}")
        seen.add(k)
    # The older matrix also ran the 5 bp cap with lag, spot-only and uneven vaults.
    if len(seen) != 19 or any(k[4] != "5" for k in set(control) - seen):
        raise ValueError("Missing shared zero-trim controls")
    print(len(seen), "prior trading paths reproduced")


def save(rows, fields, length, file, check):
    if len(rows) != length or len({tuple(r[k] for k in fields) for r in rows}) != length:
        raise ValueError(f"Expected {length} unique {file} rows")
    buf = StringIO()
    writer = csv.DictWriter(buf, list(rows[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    path = HERE / file
    if check:
        if path.read_text(encoding="utf-8") != buf.getvalue():
            raise ValueError(f"Results changed for {file}")
    else:
        path.write_bytes(buf.getvalue().encode())
    print(file, len(rows), "rows")


def export(log, check):
    if "test result: ok. 2 passed" not in log:
        raise ValueError("Both external-only tests must pass")
    rows = read_rows(log, "ONLY,", FIELDS)
    queue = read_rows(log, "WAITQ,", QUEUE)
    for r in rows:
        for k in AMOUNTS:
            r[k] = format(D(r[k]).scaleb(-6), "f")
        for a in ("base", "quote"):
            if D(r[f"srlp_{a}_fees"]) + D("0.000001") < D(r[f"gross_{a}"]) * D("0.003"):
                raise ValueError("Ordinary fee floor missed")
        if int(r["cap_bps"]) == 0 and int(r["fills"]):
            raise ValueError("Unexpected outside funding")
        for h in ("now", "1h", "6h"):
            paid = r[h + "_status"] in ("flat", "paid")
            if any(bool(r[h + "_" + a + "_loss_pct"]) != paid for a in ("base", "quote")):
                raise ValueError("Inconsistent payout")
        r["matched_input_pct"] = f'{100 * D(r["matched"]) / D(r["net"]):.6f}'
        r["potential_retained_pct"] = f'{2 * D(r["extra_depth_pct"]):.6f}'
        if r["valuation"] == "spot" and r["base_deposit"] == "250000" and r["spot_only"] == "false" and (
                r["wait_s"] == "0" and r["edge_bps"] == "1" and r["cap_bps"] != "5"):
            trials = [s for s in queue if all(s[k] == r[k] for k in ("market", "cap_bps", "periodic"))]
            if len(trials) != int(r["events"]) or sum(s["observed_ms"] == "0" and s["outcome"] != "open"
                                                     for s in trials) != int(r["immediate_exits"]):
                raise ValueError("Exit counts differ")
    for s in queue:
        if any(bool(s[k]) != (s["outcome"] != "open") for k in ("base_loss_pct", "quote_loss_pct")):
            raise ValueError("Open request incorrectly marked as paid")
    compare_controls(rows)
    save(rows, KEY, 66, "external-only.csv", check)
    save(queue, QUEUE[:4], 708, "external-exits.csv", check)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    validate_fixture()
    if args.log:
        transcript = args.log.read_text(encoding="utf-8")
    else:
        transcript = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib",
             "spot_depth::inventory::incremental::taper::historical_hlp::paired_flash::external_only::",
             "--", "--skip", "external_only::loss_attribution::", "--nocapture", "--test-threads=1"],
            cwd=HERE.parents[1], text=True,
        )
    export(transcript, args.check)
