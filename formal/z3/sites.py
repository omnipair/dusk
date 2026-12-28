#!/usr/bin/env python3
"""Every place in the program where a value can change without an error.

The release build checks `+ - * /`, so those abort on overflow. What is left can change a value
silently, and this script finds all of it:

  cast    narrowing and sign casts (`as`)
  shift   left shifts
  wrap    `wrapping_*`, `overflowing_*` and `unchecked_*` calls
  clamp   `saturating_add`, `saturating_mul`, `saturating_pow`, and the largest or a zero value
          used in place of a result that does not fit

It compares what it finds with `sites.toml`, which names the proof for every function. The check
fails for a new site, for a function whose code changed since its proof was written, and for a
proof that does not exist.

    python3 sites.py            compare with sites.toml
    python3 sites.py --list     print the sites that were found
    python3 sites.py --record   store the current counts and code; new functions get no proof
"""

import json
import os
import pathlib
import re
import subprocess
import sys
import tomllib
from collections import Counter, defaultdict

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))

from source import REPO, Source, lean_theorems  # noqa: E402

TABLE = HERE / "sites.toml"
KINDS = ("cast", "shift", "wrap", "clamp")

# Clippy knows the types, so it separates casts that can lose something from widening ones.
CASTS = ["cast_possible_truncation", "cast_sign_loss", "cast_possible_wrap"]
# Every deployable build: devnet and tests, mainnet, and the one-off retirement program.
BUILDS = [[], ["production"], ["production", "legacy-retirement"]]
SHIFT = re.compile(r"<<(?!=)")
WRAPPING = re.compile(r"\b(?:wrapping|overflowing|unchecked)_\w+\s*\(")
CLAMP = re.compile(
    r"\bsaturating_(?:add|mul|pow|add_signed)\s*\("
    r"|\.(?:unwrap_or|map_or)\((?:u128::from\()?[iu]\w+::MAX\b"
)
ZERO = re.compile(r"\.unwrap_or\(0\)")
NUMERIC_CAST = re.compile(r"\bas\s+(\w+)")
SOLANA_ONLY = re.compile(r'^\s*#\[cfg\(target_os = "solana"\)\]')
NUMBERS = {"u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize"}


def clippy_casts(features):
    command = ["cargo", "clippy", "-p", "dusk", "--lib", "--message-format=json"]
    if features:
        command += ["--features", ",".join(features)]
    command += ["--", "--cap-lints", "warn", "-A", "clippy::all"]
    for lint in CASTS:
        command += ["--force-warn", f"clippy::{lint}"]
    run = subprocess.run(command, cwd=REPO, capture_output=True, text=True, env=os.environ)
    if run.returncode != 0:
        sys.exit(f"clippy failed:\n{run.stderr[-2000:]}")
    seen = set()
    for line in run.stdout.splitlines():
        message = json.loads(line).get("message")
        code = ((message or {}).get("code") or {}).get("code", "")
        if code.removeprefix("clippy::") not in CASTS:
            continue
        span = next(s for s in message["spans"] if s["is_primary"])
        span["file_name"] = span["file_name"].replace("\\", "/")
        # A cast inside a macro call is reported at the macro: follow it to our source.
        while span.get("expansion") and not span["file_name"].startswith("programs/dusk/src"):
            span = span["expansion"]["span"]
            span["file_name"] = span["file_name"].replace("\\", "/")
        if span["file_name"].startswith("programs/dusk/src/"):
            # A cast ends on the last line of a multi-line expression.
            path = span["file_name"].removeprefix("programs/dusk/src/")
            seen.add((path, span["line_end"], span["column_end"]))
    if not seen:
        sys.exit("clippy reported no casts at all: the lints did not run")
    return seen


def casts(source):
    """Lossy casts of every build, and all numeric casts in code only Solana compiles."""
    # Keep the payout proof tied to its conversion after moving from
    # an unchecked cast to try_from. The checked branch must also fit.
    for path, line in text(source, re.compile(r"\bu64::try_from\(")):
        if source.function(path, line)[1] == "split_hlp_leftover":
            yield path, line
    seen = set().union(*map(clippy_casts, BUILDS))
    for path, line, _ in seen:
        if path in source.lines:
            yield path, line
    for path, lines in source.lines.items():
        for number, line in enumerate(lines, 1):
            if SOLANA_ONLY.match(line):
                for inner in source.block(path, number + 1):
                    for cast in NUMERIC_CAST.finditer(source.code(path, inner)):
                        if cast.group(1) in NUMBERS:
                            yield path, inner


def text(source, pattern):
    """Lines of shipped code that match, once per match."""
    for path, lines in source.lines.items():
        for number in range(1, len(lines) + 1):
            for _ in pattern.finditer(source.code(path, number)):
                yield path, number


def zero_fallbacks(source):
    """`.unwrap_or(0)` that ends a checked calculation, not one that reads an optional input."""
    for path, lines in source.lines.items():
        for number in range(1, len(lines) + 1):
            code = source.code(path, number)
            for found in ZERO.finditer(code):
                first, _ = source.function(path, number)
                # The statement up to the call. The `;` that ends it must not count, or a fallback
                # that ends its line, `checked_mul_div(..).unwrap_or(0);`, would never be found.
                lines_before = (source.code(path, n) for n in range(max(first, 1), number))
                before = " ".join([*lines_before, code[: found.start()]])
                if "checked_" in re.split(r"[;{}]", before)[-1]:
                    yield path, number


def collect(source):
    patterns = [("shift", SHIFT), ("wrap", WRAPPING), ("clamp", CLAMP)]
    found = [("cast", casts(source))] + [(kind, text(source, pattern)) for kind, pattern in patterns]
    found.append(("clamp", zero_fallbacks(source)))
    functions = defaultdict(list)
    for kind, sites in found:
        for path, number in sites:
            first, name = source.function(path, number)
            functions[path, name].append((kind, number, first))
    return functions


def z3_proofs():
    return set(re.findall(r'^@proof\("([^"]+)", "([^"]+)"\)', (HERE / "widths.py").read_text(), re.M))


def constant_only(code):
    """The site is `1 << k` or a cast of a named constant, so the compiler evaluates it."""
    return re.search(r"\b1(?:_?u\d+|_?i\d+)?\s*<<|\b[A-Z][A-Z0-9_]+ as \w+", code) is not None


def check(source, functions, recorded):
    theorems, solved = lean_theorems(), z3_proofs()
    for key in sorted(functions.keys() | recorded.keys()):
        name = " ".join(key)
        if key not in recorded:
            yield f"{name}: new, {dict(Counter(kind for kind, *_ in functions[key]))}"
            continue
        if key not in functions:
            yield f"{name}: listed, but it has no site any more"
            continue
        entry, sites = recorded[key], functions[key]
        count = Counter(kind for kind, *_ in sites)
        if any(count[kind] != entry.get(kind, 0) for kind in KINDS):
            yield f"{name}: found {dict(count)}, recorded {({k: entry[k] for k in KINDS if k in entry})}"
        if entry.get("code", "") != code_of(source, key[0], sites):
            yield f"{name}: the code changed since its proof was checked"
        proofs = entry.get("proof", [])
        if not proofs and sum(count[kind] for kind in KINDS[:3]):
            yield f"{name}: no proof"
        if count["clamp"] and not entry.get("clamped"):
            yield f"{name}: nothing says why its clamp is right"
        for proof in proofs:
            if proof == "z3":
                if key not in solved:
                    yield f"{name}: not in widths.py"
            elif proof == "constant":
                for kind, number, _ in sites:
                    if kind != "clamp" and not constant_only(source.code(key[0], number)):
                        yield f"{name}: line {number} is not a constant"
            elif proof == "word":
                for kind, number, _ in sites:
                    targets = set(NUMERIC_CAST.findall(source.code(key[0], number))) & NUMBERS
                    if kind == "cast" and not targets <= {"u64", "usize"}:
                        yield f"{name}: line {number} casts to {targets}"
            elif proof not in theorems:
                yield f"{name}: there is no Lean theorem {proof}"
    for key in sorted(solved - recorded.keys()):
        yield f"{' '.join(key)}: proved in widths.py, but not listed"


def code_of(source, path, sites):
    """Fingerprint of the functions a key stands for: names can repeat in a file."""
    firsts = sorted({first for _, _, first in sites if first})
    return "+".join(source.fingerprint(path, first) for first in firsts)


def record(source, functions, recorded):
    out = [
        "# Every function where a value could change without an error, and why it does not.",
        "# Checked by sites.py, which explains the four kinds and stores `code` with --record.",
        "#",
        "#   z3         a proof in widths.py",
        "#   Dusk.*     a Lean theorem about the whole function, at machine width",
        "#   constant   the compiler evaluates it: a power of two, or a named constant that fits",
        "#   word       u64 and usize, both 64 bits on Solana, in code only Solana compiles",
        "#   clamped    why the substituted value is the right one",
    ]
    for key in sorted(functions):
        entry, sites = recorded.get(key, {}), functions[key]
        count = Counter(kind for kind, *_ in sites)
        out += ["", "[[site]]", f'file = "{key[0]}"', f'function = "{key[1]}"']
        out += [f"{kind} = {count[kind]}" for kind in KINDS if count[kind]]
        if code := code_of(source, key[0], sites):
            out.append(f'code = "{code}"')
        if proofs := entry.get("proof"):
            out.append(f"proof = {json.dumps(proofs)}")
        if clamped := entry.get("clamped"):
            out.append(f"clamped = {json.dumps(clamped, ensure_ascii=False)}")
    TABLE.write_text("\n".join(out) + "\n")


def main():
    profile = tomllib.loads((REPO / "Cargo.toml").read_text())["profile"]["release"]
    if profile.get("overflow-checks") is not True:
        sys.exit("the release profile no longer checks overflow, so plain arithmetic can wrap too")

    source = Source("dusk")
    functions = collect(source)
    total = sum(map(len, functions.values()))
    if "--list" in sys.argv:
        for (path, function), sites in sorted(functions.items()):
            for kind, number, _ in sorted(sites, key=lambda site: site[1]):
                print(f"{path}:{number}\t{function}\t{kind}\t{source.lines[path][number - 1].strip()[:110]}")
        return

    recorded = {}
    if TABLE.exists():
        for entry in tomllib.loads(TABLE.read_text()).get("site", []):
            recorded[entry["file"], entry["function"]] = entry
    if "--record" in sys.argv:
        record(source, functions, recorded)
        print(f"recorded {total} sites in {len(functions)} functions")
        return
    problems = list(check(source, functions, recorded))
    if problems:
        print("\n".join(problems))
        sys.exit(f"{len(problems)} problems")
    print(f"{total} sites in {len(functions)} functions, each with a proof or a reason")


if __name__ == "__main__":
    main()
