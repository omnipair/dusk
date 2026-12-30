"""Reprice signed hLP exits without Dusk's converter, yield formula or rounding."""
import argparse
import csv
from decimal import Decimal as D, getcontext
from pathlib import Path

getcontext().prec = 50
ROOT = Path(__file__).resolve().parent
FIELDS = ("clock stream base_hlp quote_hlp keeper_mode vault mark_e18 target_atoms "
          "opposite_atoms base_income_atoms quote_income_atoms").split()


def rows(name):
    with (ROOT / name).open(newline="", encoding="utf8") as f:
        return list(csv.DictReader(f))


def extract(log):
    with log.open(encoding="utf8") as f:
        records = sorted(line.split("EXIT ")[1].split() for line in f if "EXIT " in line)
    if len(records) != 132 or any(len(r) != len(FIELDS) for r in records):
        raise ValueError("Expected both fixed and timed execution tests, run with --nocapture")
    with (ROOT / "exit-legs.csv").open("w", newline="", encoding="utf8") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(FIELDS)
        writer.writerows(records)


def reprice(row, ratio=D(1), spread=D(0)):
    # All fixtures have six decimals on both tokens. The price is quote per base.
    p = D(row["mark_e18"]) * ratio / 10**18
    is_base = row["vault"] == "0"
    original = D(row["base_hlp" if is_base else "quote_hlp"]) * 10**6
    # Convert principal into quote, then compare against the value of holding.
    own, other = (p, D(1)) if is_base else (D(1), p)
    hold = original * own
    signed = D(row["opposite_atoms"]) * other
    value = D(row["target_atoms"]) * own + signed
    earnings = D(row["base_income_atoms"]) * p + D(row["quote_income_atoms"])
    principal = 100 * (value - hold) / hold
    net = 100 * (value + earnings - spread * abs(signed) - hold) / hold
    return principal, net, 100 * signed / hold


def check():
    reported = {}
    for clock, name, mode in [("fixed", "spot-execution.csv", "keeper_every_n_orders"),
                              ("timed", "slot-replay.csv", "external_enabled")]:
        for r in rows(name):
            b = r["base_hlp"]
            q = r.get("quote_hlp", str(500_000 - int(b)))
            for v, label in enumerate(["base", "quote"]):
                key = clock, r["stream"], b, q, r[mode], str(v)
                if key in reported:
                    raise ValueError(key)
                reported[key] = tuple(D(r[label + "_" + k + "_pct"]) for k in ["principal", "net"])

    exits = rows("exit-legs.csv")
    if len(reported) != 132 or len(exits) != len(reported):
        raise ValueError("Incomplete comparisons")
    maximum = D(0)
    for r in exits:
        key = tuple(r[k] for k in FIELDS[:6])
        expected = reported.pop(key)
        principal, net, signed = reprice(r)
        error = max(abs(principal - expected[0]), abs(net - expected[1]))
        # Two separate integer conversions in the program, plus printed rounding.
        original = D(r["base_hlp" if r["vault"] == "0" else "quote_hlp"]) * 10**6
        if error > D("0.000005") + 200 / original:
            raise ValueError((key, expected, principal, net))
        maximum = max(maximum, error)
        if r["clock"] == "timed" and r["stream"] == "GWrm":
            shocks = [reprice(r, D(i)/100)[1] for i in (90, 95, 99, 100, 101, 105, 110)]
            cost = reprice(r, spread=D("0.003"))[1]
            print(*key, *(f"{x:.5f}" for x in [signed, *shocks, cost]))
    print(f"Checked {len(exits)} signed exits. Maximum difference {maximum:.9f} pp.")
    for clock in ("fixed", "timed"):
        group = [r for r in exits if r["clock"] == clock]
        for ratio in (D("0.90"), D(1), D("1.10")):
            worst = min(group, key=lambda r: reprice(r, ratio)[1])
            print("Worst", ratio, *(worst[k] for k in FIELDS[:6]), f"{reprice(worst, ratio)[1]:.5f}%")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, help="refresh exit-legs.csv from a Rust replay log")
    args = parser.parse_args()
    if args.log:
        extract(args.log)
    print("clock stream base quote keeper vault opposite% -10% -5% -1% mark +1% +5% +10% 30bp")
    check()
