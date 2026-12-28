"""Offline entry points for local verification. No publishing, deployments or Git writes."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import argparse
import json
import os
import re
import subprocess
import sys

from closeout import FILES, HERE, MODEL, ROOT, price_evidence, price_passed, save

WORK = ROOT / "target/fv"


def run(name, args, cwd=ROOT, env=None, required=True):
    print(name, flush=True)
    log = WORK / f"{name}.log"
    with log.open("wb") as out:
        check = subprocess.run(args, cwd=cwd, env={**os.environ, "CARGO_NET_OFFLINE":"true",
            "PYTHONUTF8":"1", "PI_STRICT_GROSS":"0", "PI_EQUAL_NET":"0", **(env or {})}, stdout=out, stderr=subprocess.STDOUT)
    if check.returncode and required:
        raise SystemExit(f"{name} failed. See {log}")
    return check.returncode


def binaries():
    run("executables", ["cargo", "test", "--locked", "--lib", "--no-run", "-p", "dusk",
                         "-p", "leverage_delegate", "--message-format=json"])
    result = {}
    for line in (WORK / "executables.log").read_text(encoding="utf-8").splitlines():
        if line.startswith("{"):
            event = json.loads(line)
            if event.get("executable") and event.get("profile", {}).get("test"):
                result[event["target"]["name"]] = event["executable"]
    if set(result) != {"dusk", "leverage_delegate"}:
        raise ValueError(f"Expected both program test binaries, found {list(result)}")
    return result


def price():
    exe = binaries()["dusk"]
    failed, observations = [], []
    for mode in ("verified", "net", "strict"):
        for seed in range(1,7):
            name = f"pi-{mode}-{seed}"
            status = run(name, [exe,"price_integrity","--nocapture","--test-threads=1"], required=False,
                         env={"PI_CASES":"120", "PI_SEED":str(seed), "PI_EQUAL_NET":str(int(mode == "net")),
                              "PI_STRICT_GROSS":str(int(mode == "strict"))})
            if mode == "strict":
                if status:
                    observations.append(name)
            elif status or not price_passed(WORK / f"{name}.log",mode,seed):
                failed.append(name)
    print(f"Strict gross diagnostics with differences: {observations}")
    if failed:
        raise SystemExit(f"Failed acceptance runs: {failed}")
    save(WORK / 'price-evidence.json', price_evidence(WORK))


def record():
    programs = binaries()
    for seed in range(1,5):
        folder = WORK / f"seed{seed}"
        folder.mkdir(exist_ok=True)
        start = {f: f.stat().st_mtime_ns for f in folder.glob("*.txt")}
        for program, exe in programs.items():
            run(f"record-{seed}-{program}", [exe,"formal","--ignored"],
                env={"DUSK_VECTOR_SEED":str(seed),"DUSK_VECTOR_DIR":str(folder),"DUSK_VECTOR_SCALE":"1"})
        if any(f.exists() and f.stat().st_mtime_ns == stamp for f, stamp in start.items()):
            raise ValueError(f"stale vector file in {folder}")
    # No automatic baseline update. A stale or missing file must be reviewed.
    recorded = sorted(f"{p.parent.name}/{p.name}" for p in WORK.glob("seed[1-4]/*.txt"))
    expected = json.loads((HERE / "closeout-baseline.json").read_text())["files"]
    if recorded != expected:
        raise ValueError("missing or unexpected vector files")


def compare(jobs=1):
    files = sorted(WORK.glob("seed[1-4]/*.txt"))
    for suffix, model, extra in [("", "Differential.lean", ["--all"]), ("new", "DifferentialNew.lean", [])]:
        paths = [str(f) for f in files if (f.name in FILES) == bool(suffix)]
        name = "final-diff" + suffix
        command = ["lake","env","lean","--run",model,*extra]
        if jobs == 1 or suffix:
            run(name, [*command, *paths], MODEL)
            continue
        # Each comparator file starts from an empty state. Preserve seed and file order.
        def replay(seed):
            subset = [f for f in paths if Path(f).parent.name == f"seed{seed}"]
            part = f"{name}-seed{seed}"
            run(part, [*command, *subset], MODEL)
            return (WORK / f"{part}.log").read_bytes()

        with ThreadPoolExecutor(max_workers=jobs) as executor:
            data = b"".join(executor.map(replay, range(1, 5)))
        (WORK / f"{name}.log").write_bytes(data)


def main():
    global WORK
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, default=WORK, help="separate folder for this run")
    parser.add_argument("--previous", type=Path, help="reviewed reference for the V12 gate")
    parser.add_argument("stage", choices=("lean", "price", "record", "compare", "sensitivity",
                        "z3", "litesvm", "quick", "gate"))
    parser.add_argument("--jobs", type=int, choices=range(1, 5), default=1, help="concurrent comparison seeds")
    args = parser.parse_args()
    stage = args.stage
    WORK = args.work.resolve()
    if args.previous and (stage != "gate" or args.previous.resolve() == WORK):
        parser.error("--previous needs gate and a separate --work folder")
    WORK.mkdir(parents=True, exist_ok=True)
    if stage == "lean":
        run("lake-final", ["lake", "build"], MODEL)
        run("audit", ["lake", "env", "lean", "Audit.lean"], MODEL)
    elif stage == "price":
        price()
        run("rounding-boundaries", [binaries()["dusk"], "rounding_boundaries", "--nocapture", "--test-threads=1"])
        run("share-replay", [binaries()["dusk"], "share_replay", "--nocapture", "--test-threads=1"])
    elif stage == "record":
        record()
    elif stage == "compare":
        compare(args.jobs)
    elif stage == "sensitivity":
        run("sensitivity", [sys.executable,"formal/sensitivity.py",str(WORK)])
        run("input-controls", [sys.executable,"formal/input_controls.py",str(WORK)])
    elif stage == "z3":
        for test in ("z3/widths", "z3/sites", "coverage"):
            run(test.split("/")[-1], [sys.executable,f"formal/{test}.py"])
    elif stage == "litesvm":
        run("mocha", ["node", "node_modules/mocha/bin/mocha.js", "--require", "./formal/frames.cjs",
            "--require", "ts-node/register", "--extensions", "ts", "tests/v2-final-smoke.test.ts",
            "--forbid-pending"], env={"DUSK_REQUIRE_COMPLETE_CU_BASELINE":"1", "DUSK_FRAME_REPORT":str(WORK/"frames.json")})
    elif stage == "quick":
        run("coverage", [sys.executable, "formal/coverage.py"])
        run("price", [binaries()["dusk"], "price_integrity"])
    else:
        previous = ["--previous", str(args.previous.resolve())] if args.previous else []
        run("observations", [sys.executable, "formal/observations.py", str(WORK),
                             *(["--v12"] if previous else [])])
        run("guard", [sys.executable, "formal/closeout.py", "check", "--work", str(WORK), *previous])


if __name__ == "__main__":
    main()
