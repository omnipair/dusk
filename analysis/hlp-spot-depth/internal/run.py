"""Native settlement probes plus compact human-readable and machine-checkable results."""
import argparse
import csv
import os
import sys
import tempfile
from decimal import Decimal
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "pre16"))
import replay
from model import R, U, FEE, BPS, Trade, choose, net, output, screened

NATIVE = "id ordinary ordinary_price price first_b first_q last_b last_q rounding order_gap returned".split()
SPLITS = [(250000,250000), (450000,50000), (495000,5000), (499500,500), (500000,0)]
AMOUNTS = (1000, 10000, 50000, 100000, 167000, 300000)
POLICIES = ("full", "1bp", "9bp", "30bp", "screen9", "fixed9")


def scenarios():
    cases = []
    for base, quote in SPLITS:
        for side in (0, 1):
            a, b = (base*U,quote*U)[::1-2*side]
            for amount in AMOUNTS:
                g = amount*U
                for policy in POLICIES:
                    if policy == "full":
                        trade = Trade(net(g), a, b)
                    elif policy in ("screen9", "fixed9"):
                        trade = screened(g, a, b, hold_mark=policy == "fixed9")
                    else:
                        trade = choose(g, a, b, int(policy[:-2]))
                    direct = trade.direct() if trade.i + trade.o else (0,0,0,0)
                    args = [len(cases), side, base*U, quote*U, g, trade.x, trade.received,
                            *direct, *trade.debits(), int(policy == "fixed9")]
                    cases.append((args, policy, trade))
    return cases


def run(work, cases):
    os.environ.setdefault("CARGO_TARGET_DIR", str(work / "target"))
    os.environ.setdefault("CARGO_PROFILE_DEV_DEBUG", "0")
    root = work / "now"
    replay.unpack(root, replay.NOW)
    src = root / "programs/dusk/src"
    replay.append(src / "instructions/mod.rs",
                  "#[cfg(test)] pub(crate) use accounts::require_reserve_custody as replay_custody;")
    amm = src / "transitions/amm"
    replay.append(amm / "mod.rs", "std::thread_local! { pub(crate) static STUDY_BUDGET: "
                  "std::cell::Cell<Option<u64>> = std::cell::Cell::new(None); }")
    swap = amm / "swap.rs"
    marker = "if concentrated.recovery.bonus_output > 0 {"
    original = swap.read_text()
    assert original.count(marker) == 1
    swap.write_text(original.replace(marker, (HERE / "bonus.rs").read_text() + "\n" + marker))
    tests = src / "tests/transitions"
    (tests / "internal.txt").write_text(replay.lines(row[0] for row in cases))
    replay.append(tests / "amm.rs", (HERE.parent / "settlement.rs").read_text())
    replay.append(tests / "amm.rs", (HERE / "probe.rs").read_text())
    return replay.probe(root, "replay_internal_study", "INTERNAL", NATIVE, count=len(cases))


def fmt(x, denominator=U, precision=6):
    return f"{Decimal(x) / denominator:.{precision}f}"


def report(cases, data):
    results = []
    checks = {policy: [0,0] for policy in POLICIES}
    direct_count = 0
    for (args, policy, t), row in zip(cases, data, strict=True):
        ident, side, base, quote, g, x, received = args[:7]
        a, b = (base,quote)[::1-2*side]
        assert ident == row["id"] and row["ordinary"] == output(x,R), (args, row)
        assert t.i <= a and t.o <= b
        price, excess, shortage = t.audit()
        li, lo = t.debits()
        assert 0 <= li <= a and 0 <= lo <= b
        if policy != "full":
            bp = int(policy[:-2]) if policy.endswith("bp") else 9
            assert li * BPS <= a * bp and lo * BPS <= b * bp
        if policy == "fixed9":
            assert li == t.i == 0
        left, right = t.end()
        if side == 1:
            left, right = right, left
        assert abs(row["price"]*left - right*10**18) < 10**7 * left, (args, row)
        assert abs(row["price"] - row["ordinary_price"]) < 10**7 or (
            (row["price"] < row["ordinary_price"]) == (side == 0) and li > 0
        )
        if policy in ("screen9","fixed9"):
            assert received <= output(g,R)
            assert row["returned"] <= g
        expected_b, expected_q = (a-li, b-lo)[::1-2*side]
        assert row["order_gap"] == max(abs(row["first_"+k]-row["last_"+k]) for k in "bq")
        assert row["rounding"] == max(
            abs(row[order+"_"+k] - due) for order in ("first","last")
            for k,due in (("b",expected_b), ("q",expected_q))
        )
        assert row["order_gap"] <= 4 and row["rounding"] <= 6
        active = t.i + t.o > 0
        direct_count += int(active)
        checks[policy][0] += 1
        checks[policy][1] += int(row["returned"] > g)
        results.append(dict(
            id=ident, input=("base","quote")[side], base_hlp=base//U, quote_hlp=quote//U,
            gross=g//U, policy=policy, depth_input=fmt(t.i), depth_output=fmt(t.o),
            added_depth_pct=fmt(100*(t.i+t.o),R), ordinary_out=fmt(row["ordinary"]),
            trader_out=fmt(received), improvement=fmt(received-row["ordinary"]),
            ordinary_spot=fmt(row["ordinary_price"],10**18,12),
            deeper_target_spot=fmt((t.total + side*x)**2,(t.total+(1-side)*x)**2,12),
            settled_spot=fmt(row["price"],10**18,12),
            base_loss=fmt(base-expected_b), quote_loss=fmt(quote-expected_q),
            base_loss_bp=fmt((base-expected_b)*BPS,base) if base else "",
            quote_loss_bp=fmt((quote-expected_q)*BPS,quote) if quote else "",
            internal_avg_output_per_input=fmt(price.numerator,price.denominator,12) if active else "",
            direct_input_excess=fmt(excess.numerator,excess.denominator*U),
            direct_output_shortage=fmt(shortage.numerator,shortage.denominator*U),
            direct_mark_check="rejected" if active else "ordinary",
            max_exit_error_atoms=row["rounding"], max_order_gap_atoms=row["order_gap"],
            ordinary_reverse_pnl_input=fmt(row["returned"]-g),
        ))
    print(f"{len(data)} settlements with both exit orders. {direct_count} direct marks rejected.")
    for policy, (n, positive) in checks.items():
        print(f"{policy}: {positive}/{n} positive ordinary reversal results")
    return results


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work",type=Path,help="Keep files and logs in a new subdirectory")
    parser.add_argument("--check",action="store_true",help="Check the saved results without compiling")
    args = parser.parse_args()
    if not __debug__:
        parser.error("Keep assertions enabled")
    cases = scenarios()
    if args.check:
        with (HERE / "native.csv").open(newline="") as f:
            rows = [{k:int(v) for k,v in row.items()} for row in csv.DictReader(f)]
        results = report(cases, rows)
        with (HERE / "results.csv").open(newline="") as f:
            assert list(csv.DictReader(f)) == [{k:str(v) for k,v in row.items()} for row in results]
        return
    if args.work:
        args.work.mkdir(parents=True,exist_ok=True)
        work = Path(tempfile.mkdtemp(prefix="paired-",dir=args.work.resolve()))
        print(work,flush=True)
        rows = run(work,cases)
    else:
        with tempfile.TemporaryDirectory() as folder:
            rows = run(Path(folder),cases)
    results = report(cases,rows)
    replay.write_rows(HERE / "native.csv",rows)
    replay.write_rows(HERE / "results.csv",results)


if __name__ == "__main__":
    main()
