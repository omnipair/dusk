"""Reconcile the live-path captures with the files passed to both Lean comparators."""
from collections import Counter
from pathlib import Path
import argparse
import csv
import hashlib
import json
import re

from closeout import (ROOT, REGISTRY, V12_REGISTRY, boundary_evidence, digest, differential, fingerprint, host_share_evidence,
                      kani_changes_since_run, kani_evidence, liquidity_evidence, matrix, price_evidence, scan,
                      share_evidence, trade_errors)
from entry_entitlement import entitlement
from observations import entry_values
from review_admission import residual
from review_hedge import SIDES, check, indexed
from settlement_counts import rescue


def installed(work):
    counts, diagnostic, peaks = Counter(), Counter(), {}
    paths = sorted(work.glob("seed[1-4]/*-marks.tsv"))
    check(len(paths) == 16, "expected four recorders for each seed")
    for path in paths:
        stem = path.name.split("-")[0]
        lines = (path.parent/(stem+".txt")).read_text().splitlines()
        books = indexed(path.parent/(stem+"-installed.tsv"))
        marks = indexed(path)
        check(set(marks) == {n for n, fields in books.items() if fields[0] != "err"},
              (path, "missing or extra installed mark"))
        for n, mark in marks.items():
            counts["plans"] += 1
            pre, post = lines[n-1].split(" = ")
            family, *args = pre.split()
            a, out = list(map(int, args)), list(map(int, post.split()))
            if family == "rescue_settled_v2":
                a, out = rescue(a, out)
            book = list(map(int, books[n]))
            pending = False
            for i in SIDES:
                if a[14] & (1 << i) or not a[2+i]:
                    continue
                counts["active"] += 1
                # Check the installed whole claim, value allowance, dust and
                # normalized pending flag separately for both vaults.
                pending |= residual(a, out, 1-i, book, "active", diagnostic, peaks, mark)
                check(mark[5+i] == "Settled", (path, n, i, mark[5+i]))
                counts["settled"] += 1
            check(int(mark[2]) == int(pending), (path, n, "prefix"))
            counts["requires_accounts"] += pending
    check(counts["active"] > 0, "no active observations")
    counts["within_raw"] = diagnostic['inside_controller_Settled']
    for side in ('claim', 'debt'):
        counts[side + "_above_raw"] = diagnostic[side + "_outside"]
        counts["within_value_only"] += diagnostic[side + "_within_value_rounding"]
        counts["within_dust_only"] += diagnostic[side + "_dust_only"]
    check(counts["within_raw"] + counts["within_value_only"] + counts["within_dust_only"]
          == counts["active"], "unexplained controller result")
    return counts


def entries(work, counts):
    # These counts belong to the corrected four-seed run. The older deposit
    # study keeps its own reference, since later actions observe a different book.
    expected = [1493, 1405, 1464, 1410]
    observed = [counts[f"seed{s}/hlp.txt", "entry_v2"] for s in range(1, 5)]
    check(observed == expected, ("repeat deposit coverage", observed))
    values = entry_values(work, expected=sum(expected))
    rights = entitlement(work)
    check(rights["entries"] == values["entries"], "incomplete cohort comparison")
    return dict(per_seed=observed, live_down=rights["live_value_down"],
                entrant_above_backing=rights["entrant_live_credit_over_backing"],
                forfeits=rights["forfeits"], leftover=rights["has_leftover"],
                entries=values["entries"], max_nav_error_atoms=values["approximate"])


def sidecars(work):
    return {p.relative_to(work).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in work.glob("seed[1-4]/*.tsv")}


def controls(work, inventory, frozen):
    inputs = json.loads((work / "input-control.json").read_bytes())["detected"]
    check(sorted(inputs) == frozen["input_controls"] and len(set(inputs)) == 22,
          "changed input coverage")
    for index in (0, 1):
        rows = (work / f"input-control-{index}.txt").read_text(encoding="utf8").splitlines()
        log = (work / f"input-control-{index}.log").read_text(encoding="utf8")
        failures = re.findall(r"^FAILED (.*)$", log, re.M)
        matched = sum(map(int, re.findall(r"^\w+: (\d+) equal", log, re.M)))
        check(len(rows) == 22 and matched == (0 if index else 22)
              and sorted(failures) == (sorted(rows) if index else []), "incomplete input controls")
    changes = json.loads((work / "sensitivity.json").read_bytes())
    check(set(changes) == {"primary", "extra"}, "missing comparison suite")
    for group, expected in changes.items():
        for index in (0, 1):
            log = (work / f"sensitivity-{group}-{index}.log").read_text(encoding="utf8")
            if not index:
                unchanged = Counter()
                for line in log.splitlines():
                    match = re.match(r"^(\w+): (\d+) equal", line)
                    if match:
                        outside = re.search(r"(\d+) equal but outside", line)
                        unchanged[match[1]] += int(match[2]) + (int(outside[1]) if outside else 0)
                check(not (Counter(expected) - unchanged), ("missing unchanged controls", group))
            counts = Counter()
            for name, n in re.findall(r"^(\w+): .*? (\d+) DIFFERENT", log, re.M):
                counts[name] += int(n)
            check(bool(log.strip()) and dict(counts) == (expected if index else {}),
                  ("inconsistent output controls", group, index))
    fields = sum(sum(m.values()) for m in changes.values())
    exercised = set(changes["primary"]) | set(changes["extra"])
    check(fields == 1171 and exercised == {k for k, v in inventory.items() if v["outputs"]},
          "incomplete output controls")
    return dict(changed_inputs=len(inputs), changed_outputs=fields)


def baseline_delta(work, files, baseline, frozen):
    """Compare the earlier reviewed fixtures without accepting new release hashes."""
    previous = {p.relative_to(baseline).as_posix(): digest(p.read_bytes())
                for p in baseline.glob("seed[1-4]/*.txt")}
    check(digest(json.dumps(previous, sort_keys=True).encode()) == frozen["corpus_sha256"],
          "unknown reference corpus")
    check(set(previous) == set(files), "reference file list changed")
    report = (baseline / "decisions.json").read_bytes()
    check(digest(report) == frozen["decision_sha256"], "unknown decision evidence")
    meta = json.loads(report)
    check(meta["corpus"] == frozen["corpus_sha256"] and
          meta["cases"] == digest((baseline / "decisions.csv").read_bytes()), "stale decision cases")
    with (baseline / "decisions.csv").open(encoding="utf8", newline="") as stream:
        cases = list(csv.DictReader(stream))
    check(len(cases) == len({(row["file"], row["line"]) for row in cases}) == 58,
          "missing decision cases")
    for path in {r["file"] for r in cases}:
        check(path in files, "unknown case source")
        lines = (work / path).read_bytes().splitlines()
        for row in cases:
            if row["file"] != path:
                continue
            n = int(row["line"])
            check(0 < n <= len(lines) and digest(lines[n-1].rstrip()) == row["current_sha256"],
                  ("previously reviewed case changed", path, n))
    changed = sorted(k for k in files if files[k] != previous[k])
    delta = Counter()
    for name in changed:
        for folder, weight in ((work, 1), (baseline, -1)):
            with (folder / name).open("rb") as stream:
                for line in stream:
                    delta[line.split(b" ", 1)[0].decode("ascii")] += weight
    return dict(unchanged_files=len(files)-len(changed), changed_files=changed,
                row_delta_by_family={k: n for k, n in sorted(delta.items()) if n},
                unchanged_decision_cases=len(cases))


def compare(work, repeat, baseline=None):
    counts, panics, files, inventory = scan(work)
    totals, refusals = differential(work, counts)
    check(not refusals, "one-sided rejection")
    frozen = json.loads(REGISTRY.read_bytes())
    check({k:fingerprint(v) for k,v in panics.items()} == frozen["panics"], "changed helper fixtures")
    check(trade_errors(work) == frozen["trade_errors"], "changed trade refusal reasons")
    for run in (work, repeat):
        if run is None:
            continue
        check(price_evidence(run) == json.loads((run / "price-evidence.json").read_bytes()),
              "changed price evidence")
        boundary_evidence(run)
        host_share_evidence(run)
    if repeat:
        copy = {p.relative_to(repeat).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                for p in repeat.glob("seed[1-4]/*.txt")}
        check(files == copy, "changed inputs or outputs since comparison")
        original = sidecars(work)
        check(len(original) == 36 and original == sidecars(repeat), "different sidecar set or content")
    corpus = hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()
    return dict(installed=installed(work), entries=entries(work, counts),
                previous=baseline_delta(work, files, baseline, frozen) if baseline else None,
                corpus_sha256=corpus, matches_release_corpus=corpus == frozen["corpus_sha256"],
                matches_v12_corpus=V12_REGISTRY.exists() and corpus == json.loads(V12_REGISTRY.read_bytes())["corpus_sha256"],
                controls=controls(work, inventory, frozen),
                families=len(inventory), calls=sum(counts.values()),
                totals=sum(totals.values(), Counter()), intentional_helper_panics=sum(map(len, panics.values())))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    parser.add_argument("--repeat", type=Path)
    parser.add_argument("--baseline", type=Path, help="earlier approved vectors and decisions, read only")
    parser.add_argument("--emulator", type=Path, help="directory with the current frames.json and mocha.log")
    parser.add_argument("--binary", type=Path, help="match the tested SBF program and summarize the emulator run")
    parser.add_argument("--kani", type=Path, help="check the Kani log, verdicts and source manifest")
    args = parser.parse_args()
    if args.emulator and not args.binary:
        parser.error("--emulator requires --binary")
    result = compare(args.work, args.repeat, args.baseline)
    if args.binary:
        # Use only this run's wallet observations. The repeat is a reference
        # for the vector files and may predate bank-side reconciliation.
        emulator = args.emulator or args.work
        share_evidence(args.work, emulator=emulator)
        handlers = matrix(emulator, binary=args.binary)
        frames = json.loads((emulator / "frames.json").read_bytes())
        result["liquidity"] = liquidity_evidence(frames)
        result["emulator"] = dict(binary=frames["binary"], transactions=frames["transactions"],
                                  handlers=len(handlers),
                                  standalone=sum(v["success"] > 0 for v in handlers.values()))
    if args.kani:
        manifest = json.loads((args.kani / "kani-files.json").read_bytes())
        changes = kani_changes_since_run(ROOT, manifest)
        check(not changes, ("different Kani source", changes))
        result["kani_verified"] = kani_evidence(args.kani)
    print(json.dumps(result, indent=2))
