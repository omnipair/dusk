"""Export the native inventory stress tests. No external packages required."""
import argparse
import csv
from decimal import Decimal as D
from io import StringIO
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
KEY = "curve base_deposit quote_deposit input_asset limit_bps trades".split()
EXIT = KEY + (
    " trader_received vault spot opposite_units debt mark first_payment second_payment "
    "first_spot half_payment rest_payment remaining_mark half_spot joint_payment joint_spot "
    "matched_half_gross_input matched_half_payment"
).split()
LIMIT = KEY + "spot first_debt_above_cash_trade shortfall input_vault_mark".split()
EXTRA = "principal mark_loss mark_loss_pct first_loss second_loss joint_loss joint_loss_pct".split()


def rows(log, marker, fields):
    for line in log.splitlines():
        prefix = marker + ","
        if prefix not in line:
            continue
        raw = line.split(prefix, 1)[1].split(",")
        row = dict(zip(fields, raw, strict=True))
        for col in fields[len(KEY):]:
            if col in ("vault", "first_debt_above_cash_trade"):
                continue
            scale = 18 if col.endswith("spot") else 6
            row[col] = format(D(row[col]).scaleb(-scale), "f")
        if marker == "EXIT":
            principal = D(row[row["vault"].lower() + "_deposit"])
            row["principal"] = principal
            for key in ("mark", "first", "second", "joint"):
                loss = principal - D(row["mark" if key == "mark" else key + "_payment"])
                row[key + "_loss"] = loss
                if key in ("mark", "joint"):
                    row[key + "_loss_pct"] = f"{100*loss/principal:.6f}"
        yield row


def export(log, check):
    for marker, fields, name, count in [
        ("EXIT", EXIT, "inventory-exits", 800),
        ("LIMIT", LIMIT, "inventory-stress", 120),
    ]:
        data = list(rows(log, marker, fields))
        keys = {tuple(r[k] for k in KEY) + (r.get("vault"),) for r in data}
        if len(data) != count or len(keys) != count:
            raise ValueError(f"Expected {count} distinct {marker} observations")
        buf = StringIO()
        writer = csv.DictWriter(buf, fields + (EXTRA if marker == "EXIT" else []), lineterminator="\n")
        writer.writeheader()
        writer.writerows(data)
        output = HERE / (name + ".csv")
        if check:
            if output.read_text() != buf.getvalue():
                raise ValueError(f"Results differ in {output.name}")
        else:
            output.write_bytes(buf.getvalue().encode())
        print(output.name, count, "rows")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, help="Use a saved single-threaded test transcript")
    parser.add_argument("--check", action="store_true", help="Compare with the checked-in CSV files")
    args = parser.parse_args()
    if args.log:
        log = args.log.read_text()
    else:
        log = subprocess.check_output(
            ["cargo", "test", "--locked", "-p", "dusk", "--lib", "spot_depth::inventory::",
             "--", "--nocapture", "--test-threads=1"],
            cwd=HERE.parents[1], text=True,
        )
    if "0 failed;" not in log:
        raise ValueError("Tests did not pass")
    export(log, args.check)
