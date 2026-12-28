"""Mutate a copy of one successful example per observed result shape, never the corpus.
Run at the repo root after generating target/fv/seed{1..4}. Uses only the local Lean project.
"""
from collections import Counter
from pathlib import Path
import json
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
LEAN = ROOT / "formal/lean"
EXTRA = {"limb.txt", "fee_math.txt", "divergence.txt"}
CONTEXT = {"reference", "rebuild", "curve"}


def mutate(value):
    try:
        return str(int(value) + 1)
    except ValueError:
        return "false" if value == "true" else "true"


def prepare(work):
    seen = set()
    for seed in range(1, 5):
        files = sorted((work / f"seed{seed}").glob("*.txt"))
        if not files:
            raise ValueError(f"missing seed {seed}")
        for file in files:
            context = None
            extended = int(file.name in EXTRA)
            with file.open(encoding="utf-8") as stream:
                for raw in stream:
                    call, result = raw.strip().split(" = ")
                    name = call.split(" ", 1)[0]
                    if name in CONTEXT:
                        context = raw
                    if result in {"err", "panic"}:
                        continue
                    output = result.split()
                    key = (file.name, name, len(call.split()), len(output))
                    if key in seen:
                        continue
                    seen.add(key)
                    for index, value in enumerate(output):
                        bad = output.copy()
                        bad[index] = mutate(value)
                        yield extended, file.name, context if name not in CONTEXT else None, raw, call + " = " + " ".join(bad) + "\n"


def main(work):
    records = list(prepare(work))
    results = {}
    for extra, model in enumerate(["Differential", "DifferentialNew"]):
        kind = "extra" if extra else "primary"
        samples = [(file, ctx, ok, bad) for group, file, ctx, ok, bad in records if group == extra]
        wanted = Counter(ok.split()[0] for _, _, ok, _ in samples)
        if not wanted:
            raise ValueError("empty comparison")
        for negate in (False, True):
            path = work / f"sensitivity-{kind}-{int(negate)}.txt"
            folder = path.with_suffix("")
            folder.mkdir(exist_ok=True)
            paths = []
            for name in sorted({file for file, _, _, _ in samples}):
                paths.append(str(folder / name))
                with (folder / name).open("w", encoding="utf-8") as out:
                    for file, context, ok, bad in samples:
                        if file != name:
                            continue
                        if context:
                            out.write(context)
                        out.write(bad if negate else ok)
            run = subprocess.run(["lake", "env", "lean", "--run", model + ".lean", *paths],
                                 cwd=LEAN, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8")
            path.with_suffix(".log").write_text(run.stdout, encoding="utf-8")
            actual = Counter()
            for k,v in re.findall(r"^(\w+): .*? (\d+) DIFFERENT", run.stdout, re.M):
                actual[k] += int(v)
            if run.returncode != int(negate) or actual != (dict(wanted) if negate else {}):
                raise ValueError(f"{path.name} unexpected outcome {run.returncode}, inspect its log")
        results[kind] = dict(sorted(wanted.items()))
        print(kind, len(wanted), "families,", sum(wanted.values()), "changed fields detected", flush=True)
    (work / "sensitivity.json").write_text(json.dumps(results, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "target/fv")
