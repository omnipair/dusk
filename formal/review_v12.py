"""Check the V12 replay against the unmodified, previously reviewed corpus."""
from collections import Counter, defaultdict
import csv
import json
import subprocess

from closeout import MODEL, REGISTRY, digest, save
from entry_entitlement import entitlement
from refusal_audit import decision, original
from review_integrated import baseline_delta, check, entries, installed, controls


def changes(before, after):
    """Cancel identical rows as a multiset before pairing the remaining calls."""
    def split(rows):
        result = defaultdict(Counter)
        for row, count in rows.items():
            call, value = row.split(b" = ")
            result[call][value] += count
        return result

    before, after = Counter(before), Counter(after)
    old, new = split(before - after), split(after - before)
    removed, added, reduced = Counter(), Counter(), 0
    for call in old.keys() | new.keys():
        family = call.split(b" ", 1)[0].decode()
        a, b = old[call], new[call]
        if not a or not b:
            (removed if a else added)[family] += sum((a or b).values())
            continue
        check(family == "entry_v2" and len(a) == len(b) == 1 and a.total() == b.total(),
              ("unexpected output difference", family))
        left, right = (list(map(int, next(iter(v)).split())) for v in (a, b))
        check(len(left) == len(right) == 6 and left[:-1] == right[:-1] and 0 < right[-1] < left[-1],
              "changed entry fields or nondecreasing mint")
        reduced += a.total()
    return dict(identical=(before & after).total(), reduced_mints=reduced,
                removed_inputs=removed, added_inputs=added)


def replay_decisions(work, previous, prior):
    """Reconstruct all 50 earlier refusals and eight positive controls from today's rows."""
    with (previous / "decisions.csv").open(encoding="utf8", newline="") as stream:
        cases = list(csv.DictReader(stream))
    check(len(cases) == len({(row["file"], int(row["line"])) for row in cases}) == 58,
          "incomplete or duplicate decision sample")
    cache = {}
    trace = []
    for row in cases:
        name, n = row["file"], int(row["line"])
        if name not in cache:
            cache[name] = (work / name).read_bytes().splitlines()
        rows = cache[name]
        check(0 < n <= len(rows) and digest(rows[n-1].rstrip()) == row["current_sha256"],
              "decision row changed")
        current = rows[n-1].decode().rstrip()
        check(digest(original(current).encode()) == row["original_sha256"], "original decision changed")
        kind, *args = current.split(" = ")[0].split()
        check(kind == row["family"], "decision family changed")
        curve = None
        if kind == "solve":
            curve = next((rows[i].decode().split(" = ")[0].split()[1:]
                          for i in range(n-2, -1, -1) if rows[i].startswith(b"curve ")), None)
        trace.append(" ".join(decision(kind, args, curve, row["previous"] == "success")))
    data = ("\n".join(trace)+"\n").encode()
    # Rebuild using the line endings of the verified original trace.
    raw = (previous / "decision-controls.txt").read_bytes()
    check(digest(raw) == prior["trace"] and raw.replace(b"\r\n", b"\n") == data,
          "decision arguments changed")
    sample = work / "decision-controls.txt"
    sample.write_bytes(data)
    result = subprocess.run(["lake", "env", "lean", "--run", "CheckDecisions.lean", str(sample.resolve())],
                            cwd=MODEL, capture_output=True, encoding="utf8")
    (work / "decision-controls.log").write_text(result.stdout + result.stderr, encoding="utf8")
    labels = [line[8:] for line in result.stdout.splitlines() if line.startswith("checked ")]
    check(result.returncode == 0 and labels == [r["reason"] for r in cases] and
          Counter(labels) == prior["reasons"], "decision replay did not match")
    return len(labels)


def reviewed_breaker(row, legacy):
    """Independent integer evaluation, including the unrounded admission check."""
    left, right = row.split(b" = ")
    family, *args = left.split()
    check(family == b"breaker" and len(args) == 10, "unexpected breaker row")
    last, slot, used, floor, init, stood, ceiling, absolute, narrow, debit = map(int, args)
    check(0 < ceiling <= 10_000 and narrow in (0, 1) and slot >= last, "invalid legacy fixture")
    share = ceiling if legacy else min(1_000, ceiling)
    scale, day = 10**9, 86_400_000
    elapsed = (slot - last) * 200 if last else 0
    if elapsed:
        observed = stood * scale
        if init == 0:
            if observed:
                floor, init = observed, slot + 1
        elif observed < floor and (slot + 1 - init) * 200 < day:
            floor = observed
        else:
            half = day if observed >= floor else day // 2
            whole, part = divmod(elapsed, half)
            factor = scale
            term = part * 693_147_180 // half
            for i in range(8, 0, -1):
                factor = scale - term * factor // (i * scale)
            diff = abs(observed - floor) * (factor >> min(64, whole)) // scale
            floor = observed + (diff if observed < floor else -diff)
        if floor == 0:
            init = 0
    scaled = share * floor
    if absolute:
        scaled = min(scaled, max(absolute * scale * 10_000, 500 * floor))
    if floor:
        scaled = max(scaled, scale * 10_000)
    cap = scaled // 10_000
    used = max(0, used - cap * elapsed // day)
    lane = 7_500 if narrow else 10_000
    limit = cap * lane // 10_000
    room = min((1 << 64) - 1, max(0, limit - used) // scale)
    allowed = not debit or (used + debit * scale) * 10_000**2 <= scaled * lane
    check(list(map(int, right.split())) == [used, floor, init, cap, limit, room, int(allowed)],
          "unexpected breaker output")
    past = tuple(map(int, args))
    return ((slot, ceiling, absolute, narrow), allowed,
            (past[0], *past[2:5]), (slot, used + debit * scale, floor, init), (stood, debit))


def breaker_delta(before, after):
    """Pair by recording order. A different outcome can change subsequent market states."""
    check(len(before) == len(after) == 28_000 and before[:4000] == after[:4000],
          "breaker length or decay inputs changed")
    stats = Counter()
    diverged = False
    for i in range(4000, len(before), 4):
        if (i - 4000) % 80 == 0:
            diverged = False
            states = [[(0, 0, 0, 0)] * 4 for _ in range(2)]
        accepted = [True, True]
        pending = [[], []]
        for meter, (a, b) in enumerate(zip(before[i:i+4], after[i:i+4])):
            x, y = reviewed_breaker(a, True), reviewed_breaker(b, False)
            check(x[0] == y[0], "breaker schedule, ceiling, absolute cap or lane changed")
            for index, call in enumerate((x, y)):
                check(call[2] == states[index][meter], "incorrect carried meter state")
                accepted[index] &= call[1]
                pending[index].append(call[3])
            check(diverged or x[4] == y[4], "unexplained vault input difference")
            if a == b:
                stats["unchanged"] += 1
                continue
            check(y[0][1] > 1000, "unexpected change below the default cap")
            if a.split(b" = ")[0] == b.split(b" = ")[0]:
                check(x[1] or not y[1], "same state gained room")
                stats["same_state"] += 1
            else:
                stats["later_state"] += 1
        for index in (0, 1):
            if accepted[index]:
                states[index] = pending[index]
        diverged |= accepted[0] != accepted[1]
    return stats


def reconcile(work, previous, files, counts, totals, inventory):
    check(work.resolve() != previous.resolve(), "preserve the reference directory")
    frozen = json.loads(REGISTRY.read_bytes())
    summary = baseline_delta(work, files, previous, frozen)
    prior = json.loads((previous / "decisions.json").read_bytes())
    summary["reference"] = frozen["corpus_sha256"]
    summary["current"] = digest(json.dumps(files, sort_keys=True).encode())
    summary["checked_decisions"] = replay_decisions(work, previous, prior)
    summary["changes"] = {}
    old, new = Counter(), Counter()
    policy = {}
    for name in summary["changed_files"]:
        if name in {f"seed{n}/outflow.txt" for n in range(1, 5)}:
            policy[name] = breaker_delta((previous/name).read_bytes().splitlines(),
                                         (work/name).read_bytes().splitlines())
            continue
        delta = changes((previous/name).read_bytes().splitlines(), (work/name).read_bytes().splitlines())
        summary["changes"][name] = delta
        old.update(delta["removed_inputs"])
        new.update(delta["added_inputs"])
    summary["reduced_mints"] = sum(row["reduced_mints"] for row in summary["changes"].values())
    check(len(policy) == 4 and sum(policy.values(), Counter()) ==
          Counter(unchanged=77028, same_state=6648, later_state=12324),
          "unexpected changes to the four outflow replays")
    summary["breaker"] = policy
    check((summary["unchanged_files"] + len(policy), summary["reduced_mints"], old.total(), new.total())
          == (122, 513, 2754, 2801), "reviewed row counts changed")
    check(sum(counts.values()) == prior["rows"] + new.total() - old.total(), "row totals differ")
    summary["totals"] = sum(totals.values(), Counter())
    check(summary["totals"] == Counter(prior["compared"]) + Counter(equal=7, both=40),
          "unexplained comparator totals")
    previous_entries = entitlement(previous, legacy=True)
    summary["previous_entries"] = previous_entries["entries"]
    current = entries(work, counts)
    check(current["live_down"] == current["entrant_above_backing"] == 0, "deposit entitlement changed")
    summary["entries"] = current["entries"]
    summary["installed"] = installed(work)
    summary["controls"] = controls(work, inventory, frozen)
    save(work / "v12-review.json", summary)
    return digest(json.dumps(summary, sort_keys=True).encode())
