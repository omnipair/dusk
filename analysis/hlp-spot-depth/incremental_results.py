"""Reproduce native incremental-hedge tables. Requires Python 3.10+."""
import argparse
import csv
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
KEY = "curve base_deposit quote_deposit input_asset ".split()
SCENARIO = KEY + "horizon peak_bps resale_cap_bps trades".split()
FLOW = SCENARIO + (
    " net_input inventory_fee trader_output ordinary_out_same_gross ordinary_out_same_net"
    " ordinary_spot full_spot settled_spot next_ordinary_spot next_full_spot next_spot"
    " open_at_par hedge_volume srlp_fees base_vault_fees quote_vault_fees"
    " base_close quote_close base_mark quote_mark last_order_premium"
).split()
EXIT = KEY + (
    " trades vault before_spot mark first_half second_half remaining_mark other_mark_loss after_half_spot"
    " full_first full_last joint joint_spot remaining_after_another_trade matched_gross matched_half"
).split()
REVERSE = KEY + (
    " start_spot open_at_par opposing_net_needed matched_first remaining_at_par matched_second"
    " crossing_premium after_spot default_out finer_out default_premium finer_premium"
).split()
STOP = SCENARIO + "reason previous_joint_input_vault previous_mark_input_vault previous_last_input_vault".split()


def enrich(row):
    p = D(row["settled_spot"])
    ordinary, full = (D(row[k + "_spot"]) for k in ("ordinary", "full"))
    next_ordinary, actual = (D(row[k + "_spot"]) for k in ("next_ordinary", "next"))
    gross = D(row["trades"]) * 25_000
    row["gross_input"] = gross
    row["mean_fee_bps"] = f'{10_000 * (gross - D(row["net_input"])) / gross:.6f}'
    row["spot_improvement_retained_pct"] = f"{100 * (p - ordinary) / (full - ordinary):.6f}"
    row["next_extra_depth_pct"] = f"{100 * ((next_ordinary - p) / (actual - p) - 1):.6f}"
    for side in ("base", "quote"):
        principal = D(row[side + "_deposit"])
        loss = principal - D(row[side + "_close"])
        row[side + "_close_loss_pct"] = f"{100 * loss / principal:.6f}" if principal else ""


def rows(log, marker, fields, keys):
    for line in log.splitlines():
        if marker + "," not in line:
            continue
        raw = line.split(marker + ",", 1)[1].split(",")
        row = dict(zip(fields, raw, strict=True))
        for k in ("input_asset", "vault"):
            if k in row:
                row[k] = ("base", "quote")[int(row[k])]
        for k in fields[keys:]:
            if k != "reason":
                row[k] = format(D(row[k]).scaleb(-18 if k.endswith("_spot") else -6), "f")
        if marker == "DYNAMIC":
            enrich(row)
        yield row


def export(log, check):
    for marker, name, fields, key_len, expected in (
        ("DYNAMIC", "flow", FLOW, 8, 1148),
        ("EARLY", "exits", EXIT, 6, 120),
        ("REVERSE", "reversals", REVERSE, 4, 24),
        ("STOP", "stops", STOP, 8, 4),
    ):
        records = list(rows(log, marker, fields, key_len))
        unique = {tuple(r[k] for k in fields[:key_len]) for r in records}
        if len(records) != expected or len(unique) != expected:
            raise ValueError(f"Expected {expected} distinct {name} observations")
        buf = StringIO()
        writer = csv.DictWriter(buf, list(records[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(records)
        output = HERE / f"incremental-{name}.csv"
        if check:
            if output.read_text(encoding="utf-8") != buf.getvalue():
                raise ValueError(f"Results differ in {output.name}")
        else:
            output.write_bytes(buf.getvalue().encode())
        print(output.name, len(records), "rows")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, help="Saved single-threaded incremental test transcript")
    parser.add_argument("--check", action="store_true", help="Compare without rewriting the CSVs")
    args = parser.parse_args()
    if args.log:
        transcript = args.log.read_text(encoding="utf-8")
    else:
        transcript = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib", "spot_depth::inventory::incremental::",
             "--", "--skip", "incremental::taper::", "--nocapture", "--test-threads=1"],
            cwd=HERE.parents[1], text=True,
        )
    if "test result: ok. 3 passed" not in transcript:
        raise ValueError("Expected three passing incremental tests")
    export(transcript, args.check)
