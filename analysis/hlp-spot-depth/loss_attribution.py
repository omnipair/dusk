"""Attribute the external-only replay in each vault's own token, Python 3.10+."""
import argparse
import csv
from decimal import Decimal as D
from pathlib import Path
import subprocess

from external_only_results import HERE, read_rows, save
from historical_results import TAPE, validate_fixture

ORDER = (
    "market schedule slot vault gross_input start_mark end_mark matched carried earlier fresh "
    "flash rebuild paid discount_bps leverage_before leverage_after debt_before debt_after "
    "closing_principal buyer_edge_bps"
).split()
TOTAL = (
    "market schedule vault deposit principal_loss standard_fee inventory_fee net_loss "
    "net_loss_pct base_fees quote_fees directed_base directed_quote fills extra_depth_pct seed"
).split()
ROUTES = {"customers": ("0", "false"), "once": ("500", "false"), "frequent": ("500", "true"),
          "cap5": ("5", "false")}


def tokens(x):
    return format(D(x).scaleb(-6), "f")


def report(log, check):
    if "test result: ok. 1 passed" not in log:
        raise ValueError("Expected one passing attribution test")
    orders = read_rows(log, "ATTR,", ORDER)
    totals = read_rows(log, "BRIDGE,", TOTAL)
    with TAPE.open(encoding="utf-8", newline="") as stream:
        tape = {r["slot"]: r for r in csv.DictReader(stream)}
    with (HERE / "external-only.csv").open(encoding="utf-8", newline="") as stream:
        controls = {(r["market"], r["cap_bps"], r["periodic"]): r for r in csv.DictReader(stream)
                    if r["spot_only"] == "false" and r["base_deposit"] == r["quote_deposit"] == "250000"
                    and r["valuation"] == "spot" and r["wait_s"] == "0" and r["edge_bps"] == "1"}

    summaries, history = [], []
    for total in totals:
        market, schedule, vault = (total[k] for k in TOTAL[:3])
        asset = ("base", "quote")[int(vault)]
        rows = [r for r in orders if (r["market"], r["schedule"], r["vault"]) == (market, schedule, vault)]
        if [r["slot"] for r in rows] != [k for k, v in tape.items() if v["market"].startswith(market)]:
            raise ValueError("Tape mismatch")
        if sum(int(r["paid"]) for r in rows) != int(total["fills"]):
            raise ValueError("Fill count mismatch")
        if schedule in ROUTES:
            control = controls.get((market, *ROUTES[schedule]))
            if (not control or any(total[k] != control[k] for k in ("fills", "extra_depth_pct"))
                    or total["net_loss_pct"] != control[asset + "_net_loss_pct"]
                    or tokens(int(total["deposit"]) - int(total["principal_loss"])) != control[asset + "_mark"]
                    or any(tokens(total[k + "_fees"]) != control[asset + "_vault_" + k + "_fees"]
                           for k in ("base", "quote"))):
                raise ValueError(f"Previous result changed for {market} {schedule} {asset}")

        deposit = int(total["deposit"])

        def pct(amount):
            return f"{100 * D(amount) / deposit:.6f}"

        accum = {k: 0 for k in ORDER[7:13]}
        opening = deposit - int(total["seed"])
        large = 0
        count = 0
        for row in rows:
            source = tape[row["slot"]]
            costs = {k: int(row[k]) for k in accum}
            for k, v in costs.items():
                accum[k] += v
            own = costs["earlier"] + costs["fresh"]
            if int(row["gross_input"]) >= 100_000 * 10**6:
                count += 1
                large += own
            if opening - sum(costs.values()) != int(row["closing_principal"]):
                raise ValueError("Unexplained change in principal")
            opening = int(row["closing_principal"])
            item = dict(row, vault=asset, origin=source["origin"], input_token=("base", "quote")[int(source["side"])],
                        own_order_pct=pct(own), carried_pct=pct(costs["carried"]), flash_pct=pct(costs["flash"]),
                        order_and_gap_pct=pct(sum(costs.values())))
            for k in ["gross_input", *accum, "debt_before", "debt_after", "closing_principal"]:
                item[k] = tokens(row[k])
            for k in ("start_mark", "end_mark"):
                item[k] = format(D(row[k]).scaleb(-18), "f")
            history.append(item)

        gross = int(total["seed"]) + sum(accum.values())
        credits = int(total["standard_fee"]) + int(total["inventory_fee"])
        if (gross != int(total["principal_loss"]) or gross - credits != int(total["net_loss"])
                or pct(gross - credits) != total["net_loss_pct"]):
            raise ValueError("Unexplained change in net loss")
        own = accum["earlier"] + accum["fresh"]
        dust = int(total["seed"]) + accum["matched"] + accum["rebuild"]
        item = dict(market=market, schedule=schedule, vault=asset, events=len(rows), fills=total["fills"],
                    extra_depth_pct=total["extra_depth_pct"], own_order_pct=pct(own),
                    carried_pct=pct(accum["carried"]), flash_pct=pct(accum["flash"]),
                    rounding_pct=pct(dust), principal_loss_pct=pct(gross),
                    standard_fee_pct=pct(total["standard_fee"]), inventory_fee_pct=pct(total["inventory_fee"]),
                    net_loss_pct=total["net_loss_pct"], large_orders=count, large_own_order_pct=pct(large))
        for k in TOTAL[3:8] + TOTAL[9:13] + ["seed"]:
            item[k] = tokens(total[k])
        item.update({k: tokens(v) for k, v in accum.items()})
        summaries.append(item)
    save(summaries, TOTAL[:3], 42, "loss-attribution.csv", check)
    save(history, ORDER[:4], 3304, "loss-by-order.csv", check)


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
            ["cargo", "test", "--locked", "-p", "dusk", "--lib", "external_only::loss_attribution::",
             "--", "--nocapture", "--test-threads=1"], cwd=HERE.parents[1], text=True,
        )
    report(transcript, args.check)
