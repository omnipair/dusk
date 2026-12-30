"""Replay either historical spot instruction against the pinned current settlement."""
import argparse
import csv
import io
import os
from pathlib import Path
import re
import subprocess
import tarfile
import tempfile
from decimal import Decimal

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
BEFORE_14 = "a3bcf0e625f154ea87dd3fee719691dace73a7d1"
OLD = "0603d71ab3a047c4e7ee1cf5c12ff51e796df013"
NOW = "aec79de41202af1634756786db0a0a8234fb3acd"
UNIT = 10**6
R = 1_000_000 * UNIT
CASES = "id side gross base quote index_bps fee_bps".split()
OLD_FIELDS = ("id pre_x pre_y out passive_out eligible base_eligible quote_eligible paid_b paid_q "
              "end_x end_y cash_x cash_y shares shares_b shares_q xb yb xq yq db dq "
              "principal_b principal_q fee_balance start_b_nad start_q_nad end_b_nad end_q_nad").split()
OLD_FIELDS += ["exit_"+order+"_"+k for order in ("in", "out") for k in ("ok","b","q","x","y")]


def scenarios():
    cases = []
    for b, q in [(500000, 0), (0, 500000), (250000, 250000), (0, 0)]:
        for side in (0, 1):
            for size in (1000, 10000, 100000, 167000, 300000):
                for index in ((0, 100) if size == 100000 and b+q else (0,)):
                    cases.append([len(cases), side, size*UNIT, b*UNIT, q*UNIT, index, 30])
    # Isolate pricing without swap fees. Modern rounding is reported separately.
    for b, q in [(500000, 0), (0, 500000), (250000, 250000)]:
        cases.append([len(cases), 0, 100000*UNIT, b*UNIT, q*UNIT, 0, 0])
    return cases


def unpack(path, rev):
    git = os.environ.get("REPLAY_GIT", "git")
    sources = ["Cargo.toml", "Cargo.lock", "programs"]
    if rev == NOW:
        sources += ["tests/fixtures"] + [
            "analysis/op-gamm-implementation-2026-10-30/" + x + "invariant-reference.csv" for x in ("", "local-")
        ]
    data = subprocess.check_output([git, "archive", rev, *sources], cwd=ROOT)
    with tarfile.open(fileobj=io.BytesIO(data)) as tar:
        tar.extractall(path, filter="data")


def probe(path, name, marker, fields, package="dusk", count=None):
    cmd = ["cargo", "test", "--locked", "-j", "5", "-p", package, "--lib",
           name, "--", "--nocapture", "--test-threads=1"]
    proc = subprocess.run(cmd, cwd=path, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    (path.parent / (name+".log")).write_text(proc.stdout)
    if proc.returncode:
        print("\n".join(proc.stdout.splitlines()[-25:]))
        raise RuntimeError(f"See {path.parent / (name+'.log')}")
    data = [line.split(marker+",", 1)[1].split(",") for line in proc.stdout.splitlines() if marker+"," in line]
    assert len(data) == (len(scenarios()) if count is None else count), (name, len(data))
    return [dict(zip(fields, map(int, row), strict=True)) for row in data]


def append(file, body):
    with file.open("a") as f:
        f.write("\n" + body + "\n")


def write_rows(file, rows):
    with file.open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def lines(data):
    return "".join(",".join(map(str,row)) + "\n" for row in data)


def historical(work, pre14):
    root = work / "old"
    unpack(root, BEFORE_14 if pre14 else OLD)
    package = "omnipair-v2" if pre14 else "dusk"
    src = root / "programs" / package / "src"
    swap = src / "instructions/spot/swap.rs"
    source = swap.read_text().split("fn charge_fee<'info>", 1)[1]
    fee_end = "let fee_credit = move_swap_fee" if pre14 else "let transfer_fee ="
    fee = source[source.index("let total_fee ="):source.index(fee_end)]
    # PR 14 changed the post-swap signature, the fee transfer timing and
    # the instruction update. The solver and both actual handlers stay intact.
    args = "market, pre.receipts, slot" if pre14 else "market, asset, pre.receipts, slot"
    bridge = (HERE / "old_swap.rs").read_text()
    bridge = bridge.replace("// HISTORICAL_BASE_FEE", fee.replace("ctx.accounts.market.", "market."))
    bridge = bridge.replace("// HISTORICAL_FEE_FIELD", "" if pre14 else "total_fee,")
    bridge = bridge.replace("// HISTORICAL_POST_SWAP", f"let receipts = maybe_rebalance_hlp_after_swap({args})?;")
    append(swap, bridge)
    tests = src / "tests/transitions"
    (tests / "cases.txt").write_text(lines(scenarios()))
    update = "m.checkpoint_hlp_vaults(1).unwrap(); m.refresh_risk().unwrap();" if pre14 else ""
    harness = (HERE / "old_test.rs").read_text().replace("// HISTORICAL_UPDATE", update)
    append(tests / "hedge.rs", harness)
    return probe(root, "replay_historical", "HISTORICAL", OLD_FIELDS, package)


def current(work, rows):
    root = work / "now"
    unpack(root, NOW)
    src = root / "programs/dusk/src"
    append(src / "instructions/mod.rs", "#[cfg(test)] pub(crate) use accounts::require_reserve_custody as replay_custody;")
    tests = src / "tests/transitions"
    (tests / "cases.txt").write_text(lines(
        [r[k] for k in CASES + ["out", "end_x", "end_y", "shares", "end_b_nad", "end_q_nad"]] for r in rows))
    append(tests / "amm.rs", (HERE.parent / "settlement.rs").read_text())
    append(tests / "amm.rs", (HERE/"current_test.rs").read_text())
    fields = "id current_net current_out current_spot current_paid_b current_paid_q strict_ok marked_ok delta_b delta_q hybrid_spot hybrid_x hybrid_y".split()
    fields += ["hybrid_exit_"+order+"_"+k for order in ("in","out") for k in ("b","q")]
    data = probe(root, "replay_current", "CURRENT", fields)
    # A rejection for a different reason would not establish an accounting mismatch.
    log = (work / "replay_current.log").read_text()
    for kind in ("STRICT", "MARKED"):
        expected = {row["id"] for row in rows if row["base"] + row["quote"] and not row["index_bps"]}
        for key, error in re.findall(kind + r",(\d+),(.+)", log):
            assert 'error_name: "BrokenInvariant"' in error and 'hlp/engine.rs", line: 1705' in error, error
            expected.remove(int(key))
        assert not expected, (kind, expected)
    return data


def tokens(n):
    return f"{Decimal(n) / UNIT:.6f}"


def ratio(num, den):
    return f"{Decimal(num) / den:.12f}"


def historical_custody(r):
    # The old instruction moves the input fee and any paid interest out of
    # the reserve accounts. Borrowing principal itself does not deliver tokens.
    x = R + r["base"] - r["paid_q"]
    y = R + r["quote"] - r["paid_b"]
    net = r["gross"] - r["fee_balance"]
    return (x + net, y - r["out"]) if r["side"] == 0 else (x - r["out"], y + net)


def verify(r):
    assert r["exit_in_ok"] == r["exit_out_ok"] == 1
    assert r["eligible"] == R + r["base_eligible"] + r["quote_eligible"]
    assert r["shares"] == R + r["shares_b"] + r["shares_q"]
    assert r["fee_balance"] == (r["gross"] * r["fee_bps"] + 9_999) // 10_000
    if not r["base"] + r["quote"]:
        assert r["out"] == r["passive_out"] == r["current_out"]
    for k, coin in (("b", "base"), ("q", "quote")):
        interest = r["paid_"+k] + r["d"+k] - r["principal_"+k]
        assert abs(interest - r[coin] * r["index_bps"] // 10_000) <= 1
    if r["index_bps"] or not r["base"] + r["quote"]:
        assert r["strict_ok"] == r["marked_ok"] == -1
        return
    assert r["strict_ok"] == r["marked_ok"] == 0
    # Preserving starting equity with this output would reduce ordinary K
    # even if all historical spare cash were returned to ordinary holders.
    assert (R + r["current_net"]) * (R - r["out"]) < R * R
    x, y = r["hybrid_x"], r["hybrid_y"]
    incoming, outgoing = R + r["current_net"], R - r["out"]
    assert (x + r["delta_b"], y + r["delta_q"]) == (
        (incoming, outgoing) if r["side"] == 0 else (outgoing, incoming)
    )
    assert x * y >= R * R
    assert abs(r["hybrid_spot"] * x - 10**18 * y) <= x * 10**6
    for k, coin in (("b", "base"), ("q", "quote")):
        first = r["hybrid_exit_in_"+k]
        last = r["hybrid_exit_out_"+k]
        assert abs(first - last) <= 1
        for value in (first, last):
            assert abs(value - r[coin] - r["delta_"+k]) <= 4
        if not r[coin]:
            assert r["delta_"+k] == first == last == 0


def summarize(r):
    b, q = historical_custody(r)
    active = r["strict_ok"] >= 0
    # Positive numbers here are real units left outside recorded reserve
    # cash. The old ordinary share balances also include synthetic reserves.
    row = {
        "id": r["id"], "input": ("base","quote")[r["side"]],
        "gross": tokens(r["gross"]), "base_hlp": tokens(r["base"]), "quote_hlp": tokens(r["quote"]),
        "index_bps": r["index_bps"], "fee_bps": r["fee_bps"],
        "current_out": tokens(r["current_out"]), "passive_out": tokens(r["passive_out"]),
        "old_out": tokens(r["out"]), "old_minus_passive": tokens(r["out"] - r["passive_out"]),
        "old_minus_current": tokens(r["out"] - r["current_out"]),
        "current_price": ratio(r["current_spot"], 10**18), "old_price": ratio(r["end_y"],r["end_x"]),
        "old_base_hlp_nav": ratio(r["end_b_nad"], 10**9), "old_quote_hlp_nav": ratio(r["end_q_nad"], 10**9),
        "old_base_hlp_unhedged_quote": tokens(r["yb"] - r["db"]),
        "old_quote_hlp_unhedged_base": tokens(r["xq"] - r["dq"]),
        "old_base_hlp_interest_paid_quote": tokens(r["paid_b"]),
        "old_quote_hlp_interest_paid_base": tokens(r["paid_q"]),
        "old_base_hlp_interest_left_quote": tokens(r["db"] - r["principal_b"]),
        "old_quote_hlp_interest_left_base": tokens(r["dq"] - r["principal_q"]),
        "old_unassigned_base": tokens(b - r["cash_x"]), "old_unassigned_quote": tokens(q - r["cash_y"]),
    }
    for order in ("in","out"):
        prefix = f"exit_{order}_"
        row.update({
            f"old_{order}_first_base_paid": tokens(r[prefix+"b"]),
            f"old_{order}_first_quote_paid": tokens(r[prefix+"q"]),
            f"old_{order}_first_ordinary_base": tokens(r[prefix+"x"]),
            f"old_{order}_first_ordinary_quote": tokens(r[prefix+"y"]),
            f"old_{order}_first_price_after_exit": ratio(r[prefix+"y"], r[prefix+"x"]),
            f"old_{order}_first_ordinary_k_ratio": ratio(r[prefix+"x"] * r[prefix+"y"], R * R),
        })
    row.update({
        "old_endpoint_under_current_checks": "rejected" if active else "skipped",
        "ordinary_k_ratio_if_hlp_whole": ratio((R+r["current_net"])*(R-r["out"]),R*R) if active else "",
        "alternative_base_hlp_change": tokens(r["delta_b"]) if active else "",
        "alternative_quote_hlp_change": tokens(r["delta_q"]) if active else "",
        "alternative_price": ratio(r["hybrid_spot"], 10**18) if active else "",
        "alternative_base_paid": tokens(r["hybrid_exit_in_b"]) if active else "",
        "alternative_quote_paid": tokens(r["hybrid_exit_in_q"]) if active else "",
    })
    return row


def report(rows, pre14):
    for case, row in zip(scenarios(), rows, strict=True):
        assert [row[k] for k in CASES] == case
        verify(row)
    # Sign and unit regressions for the worked examples in the study.
    assert rows[2]["out"] == 93_424_548_677 and rows[2]["delta_b"] == -3_352_149_207
    assert rows[14]["out"] > rows[14]["passive_out"] and rows[14]["delta_q"] == -2_888_384_571
    both = rows[26]
    assert both["exit_in_q"] < both["exit_out_q"]
    assert both["out"] == 93_488_130_379
    assert both["xq"] - both["dq"] == (-48 if pre14 else 8_857_568_650)
    if pre14:
        assert both["exit_out_q"] - both["exit_in_q"] == 3_176_032_236
        for r in rows:
            if r["base"] and r["quote"] and not r["index_bps"]:
                assert max(abs(r["yb"] - r["db"]), abs(r["xq"] - r["dq"])) < 150
    assert rows[3]["paid_b"] == 704_603_450 and rows[3]["current_paid_b"] == 5_000 * UNIT
    count = sum(r["strict_ok"] == 0 for r in rows)
    print(f"Verified {len(rows)} controls, {count} rejected endpoint pairs and {count} allocated alternatives")
    return [summarize(r) for r in rows]


def run(work, pre14, prefix):
    work.mkdir(parents=True, exist_ok=True)
    os.environ.setdefault("CARGO_TARGET_DIR", str(work / "target"))
    os.environ.setdefault("CARGO_PROFILE_DEV_DEBUG", "0")
    old = historical(work, pre14)
    rows = [{**dict(zip(CASES,case)),**row} for case,row in zip(scenarios(),old,strict=True)]
    write_rows(work / "historical.csv", rows)
    print(f"Replayed {len(rows)} cases before PR {14 if pre14 else 16}")
    for row, modern in zip(rows, current(work, rows), strict=True):
        assert row["id"] == modern["id"]
        row.update(modern)
    write_rows(work / "all.csv", rows)
    print("Replayed all current controls and internal settlements")
    results = report(rows, pre14)
    write_rows(HERE / (prefix + "raw.csv"), rows)
    write_rows(HERE / (prefix + "results.csv"), results)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--pre14", action="store_true", help="Use the earlier two-vault post-swap handler")
    parser.add_argument("--work", type=Path, help="Keep temporary trees and logs in a new subdirectory here")
    parser.add_argument("--check", action="store_true", help="Verify the saved numbers without compiling either tree")
    args = parser.parse_args()
    prefix = "pre14-" if args.pre14 else ""
    if not __debug__:
        parser.error("Run without -O so the accounting checks are enabled")
    if args.check:
        with (HERE / (prefix + "raw.csv")).open(newline="") as f:
            rows = [{k: int(v) for k,v in row.items()} for row in csv.DictReader(f)]
        with (HERE / (prefix + "results.csv")).open(newline="") as f:
            assert list(csv.DictReader(f)) == [
                {k: str(v) for k, v in row.items()} for row in report(rows, args.pre14)
            ]
        if args.pre14:
            with (HERE / "raw.csv").open(newline="") as f:
                for before, later in zip(rows, csv.DictReader(f), strict=True):
                    for k in CASES + ["pre_x", "pre_y", "out", "current_out"]:
                        assert before[k] == int(later[k]), (before["id"], k)
                    if not (before["base"] and before["quote"]):
                        assert all(v == int(later[k]) for k, v in before.items())
            print("Both versions agree on every fill and all 36 cases with at most one active vault")
    elif args.work:
        args.work.mkdir(parents=True, exist_ok=True)
        folder = Path(tempfile.mkdtemp(prefix=prefix or "pre16-", dir=args.work.resolve()))
        print(f"Scratch directory {folder}", flush=True)
        run(folder, args.pre14, prefix)
    else:
        with tempfile.TemporaryDirectory() as temp:
            run(Path(temp), args.pre14, prefix)
