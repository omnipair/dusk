"""Reproduce the two-vault trader-funded hedge tables with Python 3.10+."""
import argparse
import csv
from decimal import Decimal
from io import StringIO
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
KEY = "curve base_deposit quote_deposit input_asset".split()
JOINT = KEY + (
    " gross_input ordinary_out ordinary_spot combined_out combined_spot settled_out settled_spot"
    " base_vault_resold quote_vault_resold base_vault_cost quote_vault_cost"
    " initial_crossings hedge_crossings inverse_trim_atoms srlp_fee ordinary_fee"
    " simultaneous_out simultaneous_spot srlp_gap_atoms base_exit_loss_atoms quote_exit_loss_atoms"
    " next_out_gap_atoms native_rounding"
).split()
FEE = KEY + (
    " gross_input rate_bps ordinary_30bp_fee srlp_fee trader_fee settled_out settled_spot"
    " matched_out matched_spot srlp_gap_atoms base_exit_loss_atoms quote_exit_loss_atoms native_rounding"
).split()
PATH = KEY + (
    " protect_fees trades max_gap_spot max_out_gap_atoms max_crossings base_exit_loss_atoms"
    " quote_exit_loss_atoms native_rounding_count max_rate_bps settled_spot matched_spot"
    " srlp_input_fee srlp_opposite_fee max_srlp_gap_atoms"
).split()


def rows(log, marker, fields):
    for line in log.splitlines():
        if marker + "," not in line:
            continue
        raw = line.split(marker + ",", 1)[1].split(",")
        row = dict(zip(fields, raw, strict=True))
        for name in fields:
            if name.endswith("_spot"):
                scale = 18
            elif name.endswith(("_cost", "_resold")):
                scale = 12
            elif name.endswith(("_out", "_fee")):
                scale = 6
            else:
                continue
            row[name] = format(Decimal(row[name]).scaleb(-scale), "f")
        if marker == "JOINT":
            row["trader_hedge_charge"] = Decimal(row["combined_out"]) - Decimal(row["settled_out"])
            saved = Decimal(row["combined_spot"]) - Decimal(row["ordinary_spot"])
            retained = Decimal(row["settled_spot"]) - Decimal(row["ordinary_spot"])
            active = int(row["base_deposit"]) + int(row["quote_deposit"])
            row["retained_spot_benefit_pct"] = f"{100 * retained / saved:.10f}" if active else ""
        yield row


def export(log, check):
    for marker, fields, suffix, count in [
        ("JOINT", JOINT, "", 168),
        ("FEE", FEE, "-fees", 168),
        ("PATH", PATH, "-paths", 112),
    ]:
        records = list(rows(log, marker, fields))
        keys = [tuple(row[k] for k in fields[:6 if marker == "PATH" else 5]) for row in records]
        if len(records) != count or len(set(keys)) != count:
            raise ValueError(f"Expected {count} distinct {marker} cases")
        dest = HERE / f"trader-hedge{suffix}.csv"
        buf = StringIO()
        writer = csv.DictWriter(buf, fieldnames=list(records[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(records)
        if check:
            if dest.read_text(encoding="utf-8") != buf.getvalue():
                raise ValueError(f"Results differ from {dest.name}")
        else:
            dest.write_text(buf.getvalue(), encoding="utf-8", newline="\n")
        print(f"{dest.name}  {count} rows")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, help="Existing successful single-threaded Rust test log")
    parser.add_argument("--check", action="store_true", help="Compare without rewriting the tables")
    args = parser.parse_args()
    if args.log:
        log = args.log.read_text(encoding="utf-8")
    else:
        log = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib", "spot_depth::trader_hedge::",
             "--", "--nocapture", "--test-threads=1"],
            cwd=HERE.parents[1], text=True,
        )
    if "test result: ok. 3 passed" not in log:
        raise ValueError("Expected a passing trader_hedge test log")
    export(log, args.check)
