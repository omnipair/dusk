#!/usr/bin/env python3
"""Every function that rounds, and what checks it.

A function rounds when it divides, takes a remainder or a root, or calls a helper that does. `coverage.toml` says for
each of them:

  lean   the theorems about it, or its model where the definition is all there is to say
  kani   the Kani harnesses that cover its rounding
  run    `partly` or `never`: how much of its rounding the recorders run. Without it, all of it.
  why    the reason that nothing more is needed
  gap    what no theorem, harness or reason covers. A gap is listed, not hidden: the summary counts it.

The check fails for a new function, for one whose code changed since its entry was written, for one that has neither
coverage nor a stated gap, and for a name that doesn't exist, here or in the documents of this folder.

    python3 coverage.py             compare with coverage.toml
    python3 coverage.py --list      print the functions and their rounding steps
    python3 coverage.py --gaps      print the functions with a stated gap
    python3 coverage.py --record    store the current code; new functions get an empty entry
    python3 coverage.py --measure   run the recorders with the compiler's coverage, and store `run` too
"""

import bisect
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import tomllib
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor

from source import REPO, Source, lean_names

TABLE = pathlib.Path(__file__).resolve().parent / "coverage.toml"
PROGRAMS = ("dusk", "leverage_delegate", "faucet")
# Those with recorders.
RECORDED = ("dusk", "leverage_delegate")
# `\bRounding::` so that a type such as `SettlementRounding::default()` is not taken for a rounding step.
ROUNDS = re.compile(
    r"mul_div\w*|ceil_div\w*|checked_div\w*|checked_rem|div_ceil|div_euclid|div_floor\w*|div_rem\w*"
    r"|(?<![/*<&:])/(?![/*=>])|/=|%(?!\w)|isqrt\w*|sqrt\w*\(|\bRounding::\w+|ratio_\w+\(|value_at|amount_for"
    r"|denormalize_amount\w*|shares_to_debt\w*|debt_to_shares\w*|quote_exact\w*"
)
STRING = re.compile(r'"(?:\\.|[^"\\])*"')
FIELDS = ("lean", "kani", "run", "why", "gap")


def rounding(source):
    """The rounding steps of every function, as line and column."""
    steps = defaultdict(list)
    for path, lines in source.lines.items():
        for number, line in enumerate(lines, 1):
            code = STRING.sub(lambda text: " " * len(text[0]), line).split("//")[0]
            for step in ROUNDS.finditer(code):
                first, name = source.function(path, number)
                # A signature can hold a type such as `Rounding`, and a constant isn't computed at run time.
                if first and (number > first or step.start() > code.rfind("{") > 0):
                    steps[path, name, first].append((number, step.start() + 1))
    return steps


def collect():
    """Every rounding function of the programs, with its code's fingerprint and its steps."""
    found = {}
    for program in PROGRAMS:
        source = Source(program)
        for (path, name, first), steps in rounding(source).items():
            entry = found.setdefault((f"{program}/src/{path}", name), {"code": [], "steps": []})
            entry["code"].append(source.fingerprint(path, first))
            entry["steps"] += steps
    for entry in found.values():
        entry["code"] = "+".join(entry["code"])
    return found


# The measurement


def binaries():
    """The programs' unit tests, built with the compiler's coverage."""
    env = {"CARGO_TARGET_DIR": str(REPO / "target/formal-coverage"), "CARGO_PROFILE_TEST_DEBUG": "0", **os.environ}
    env["RUSTFLAGS"] = "-C instrument-coverage"
    command = ["cargo", "test", "--lib", "--no-run", "--message-format=json", *(f"-p{name}" for name in RECORDED)]
    # Build scripts and macros are instrumented too, and would leave their profiles in the repository.
    with tempfile.TemporaryDirectory() as unused:
        env["LLVM_PROFILE_FILE"] = f"{unused}/%p-%m.profraw"
        build = subprocess.run(command, cwd=REPO, env=env, capture_output=True, text=True)
    if build.returncode:
        sys.exit(build.stderr[-3000:])
    for line in build.stdout.splitlines():
        message = json.loads(line)
        if message.get("executable") and message["target"]["name"] in RECORDED:
            yield message["target"]["name"], message["executable"]


def llvm(tool, *arguments):
    folder = subprocess.run(["rustc", "--print", "target-libdir"], capture_output=True, text=True, check=True)
    path = pathlib.Path(folder.stdout.strip()).parent / "bin" / tool
    if not path.exists():
        sys.exit(f"{path} is missing: rustup component add llvm-tools")
    return subprocess.run([path, *arguments], capture_output=True, text=True, check=True).stdout


def times_run(segments, line, column):
    """How often the code at a position ran, from the segments of `llvm-cov export`."""
    index = bisect.bisect_right(segments, [line, column + 1]) - 1
    while index >= 0:
        start, _, count, counted = segments[index][:4]
        # A step between two regions belongs to the one before. A region of one column is the return of a `?`.
        following = segments[index + 1][:2] if index + 1 < len(segments) else None
        if counted and following != [start, segments[index][1] + 1]:
            return count
        index -= 1
    return 0


def measure(found):
    """For each function, `partly` or `never` if the recorders leave out some of its rounding or all of it."""
    segments = {}
    with tempfile.TemporaryDirectory() as folder:
        for program, binary in binaries():

            def run(*arguments):
                """Runs some of the tests. Every run leaves a profile, so it says where."""
                name = arguments[-1].replace("::", ".")
                env = {"DUSK_VECTOR_DIR": folder, "LLVM_PROFILE_FILE": f"{folder}/{program}-{name}.profraw"}
                command = [binary, "--ignored", *arguments]
                return subprocess.run(command, env=os.environ | env, capture_output=True, text=True, check=True).stdout

            tests = [name for name in re.findall(r"^(\S+): test$", run("--list"), re.M) if "::formal::" in name]
            with ThreadPoolExecutor(os.cpu_count()) as pool:
                list(pool.map(lambda test: run("--exact", test), tests))
            print(f"{program}: ran {len(tests)} recorders", file=sys.stderr)
            profile = f"{folder}/{program}.profdata"
            recorded = map(str, pathlib.Path(folder).glob(f"{program}-*"))
            llvm("llvm-profdata", "merge", "-sparse", "-o", profile, *recorded)
            sources = str(REPO / "programs" / program / "src")
            exported = llvm("llvm-cov", "export", binary, f"-instr-profile={profile}", "-skip-functions", sources)
            for file in json.loads(exported)["data"][0]["files"]:
                name = pathlib.Path(file["filename"]).relative_to(REPO / "programs").as_posix()
                segments[name] = file["segments"]
    result = {}
    for (path, name), entry in found.items():
        ran = [times_run(segments.get(path, []), *step) > 0 for step in entry["steps"]]
        if not all(ran):
            result[path, name] = "partly" if any(ran) else "never"
    return result


# The table


def record(found, recorded, run):
    out = [
        "# Every function that rounds, and what checks it. See coverage.py, which compares this file with the code.",
        "#",
        "#   code   fingerprint of the function, stored with --record",
        "#   lean   theorems about it, or its model where the definition is all there is to say",
        "#   kani   Kani harnesses that cover its rounding",
        "#   run    how much of its rounding the recorders run, stored with --measure. Without it, all of it.",
        "#   why    the reason that nothing more is needed",
        "#   gap    what no theorem, harness or reason covers",
    ]
    for key in sorted(found):
        entry = dict(recorded.get(key, {}))
        if run is not None:
            entry.pop("run", None)
            if key in run:
                entry["run"] = run[key]
        out += ["", "[[function]]", f'file = "{key[0]}"', f'name = "{key[1]}"', f'code = "{found[key]["code"]}"']
        out += [f"{field} = {json.dumps(entry[field], ensure_ascii=False)}" for field in FIELDS if entry.get(field)]
    TABLE.write_text("\n".join(out) + "\n")


def dead_names(names):
    """The theorems that the documents cite and that don't exist."""
    for document in sorted(TABLE.parent.glob("*.md")):
        for cited in sorted(set(re.findall(r"`([A-Z]\w*(?:\.[\w']+)+)`", document.read_text()))):
            if not cited.endswith((".lean", ".md")) and not {cited, f"Dusk.{cited}"} & names.keys():
                yield f"{document.name}: there is no {cited} in Lean"


def check(found, recorded):
    names = lean_names()
    yield from dead_names(names)
    folder = REPO / "programs/dusk/src/tests/kani"
    harnesses = set(re.findall(r"\bfn (\w+)\(", "\n".join(path.read_text() for path in folder.glob("*.rs"))))
    for key in sorted(found.keys() | recorded.keys()):
        name = " ".join(key)
        if key not in recorded:
            yield f"{name}: new, {len(found[key]['steps'])} rounding steps"
            continue
        if key not in found:
            yield f"{name}: listed, but it doesn't round any more"
            continue
        entry = recorded[key]
        if entry.get("code") != found[key]["code"]:
            yield f"{name}: the code changed since its entry was checked"
        if not any(entry.get(field) for field in ("lean", "kani", "why", "gap")):
            yield f"{name}: nothing covers it, and no gap says so"
        if entry.get("run") and not (entry.get("why") or entry.get("gap")):
            yield f"{name}: the recorders run its rounding {entry['run']}, and nothing says why that is enough"
        yield from (f"{name}: there is no {known} in Lean" for known in entry.get("lean", []) if known not in names)
        yield from (f"{name}: there is no harness {test}" for test in entry.get("kani", []) if test not in harnesses)


def main():
    found = collect()
    if "--list" in sys.argv:
        for (path, name), entry in sorted(found.items()):
            print(f"{path}\t{name}\t{' '.join(f'{line}:{column}' for line, column in entry['steps'])}")
        return
    recorded = {}
    if TABLE.exists():
        for entry in tomllib.loads(TABLE.read_text()).get("function", []):
            recorded[entry["file"], entry["name"]] = entry
    if "--record" in sys.argv or "--measure" in sys.argv:
        record(found, recorded, measure(found) if "--measure" in sys.argv else None)
        print(f"recorded {len(found)} functions")
        return
    if "--gaps" in sys.argv:
        for (path, name), entry in sorted(recorded.items()):
            if entry.get("gap"):
                print(f"{path}\t{name}\t{entry['gap']}")
        return
    if problems := list(check(found, recorded)):
        print("\n".join(problems))
        sys.exit(f"{len(problems)} problems")
    by = Counter(
        "lean" if entry.get("lean") else "kani" if entry.get("kani") else "why" if entry.get("why") else "gap"
        for entry in recorded.values()
    )
    run = Counter(entry.get("run", "all") for entry in recorded.values() if entry.get("lean"))
    gaps = sum(1 for entry in recorded.values() if entry.get("gap"))
    print(
        f"{len(found)} functions: {by['lean']} with a Lean model, {by['kani']} with Kani alone, {by['why']} that need "
        f"neither, {by['gap']} not covered. The recorders run all the rounding of {run['all']} of the {by['lean']}. "
        f"{gaps} entries state a gap (--gaps lists them)."
    )


if __name__ == "__main__":
    main()
