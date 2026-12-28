"""Match the 19 recorded cases against a fresh four-seed replay.

Usage: python formal/review_settlements.py OLD/target/fv target/fv/prior
This compares the historical 19-case corpus to the pre-augmentation replay.
Run refusal_audit.py to connect that replay to the latest 132 files.
Requires OLD/target/fv-settlements/cases.csv beside the old evidence.
Run after record and compare. No Rust or Lean code runs in this check.
"""
from collections import Counter
import csv
import json
from pathlib import Path
import sys

from closeout import ROOT, scan, digest, save, differential, fingerprint

WORK = ROOT / 'target/fv'
FIXED = {(2, 133): 'stale offset', (2, 6824): 'negative active equity',
         (3, 5230): 'negative active equity'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def survivor(row):
    args, result = row.split(' = ')
    old, wipe, fits, cash, reserve, closed, supply, book, unit, left, shares, debt, frozen, exemption, anchor = (
        map(int, args.split()[1:]))
    require(supply > 0 and left == supply - closed >= shares >= 0, 'ownership')
    claim = reserve * closed // supply
    rebuild = 0
    if not (old or wipe or frozen) and fits and shares and left:
        distance = abs(book * unit * shares // left - debt * unit)
        rebuild = int(distance > -(-book * unit // left) + unit)
    flash = not old and (wipe or not fits) and claim <= cash
    expected = [2 if flash else rebuild, rebuild, claim]
    if flash:
        expected += [0] * 5
    else:
        expected += [left - shares, 0 if rebuild else exemption, 0 if rebuild else anchor, 1, 0]
    require(list(map(int, result.split())) == expected, 'survivor decision or post-state')
    return expected[0], claim


def terminal(lines):
    counts = Counter()
    for k, row in enumerate(lines):
        if row.startswith('terminal_close '):
            require(k > 0 and lines[k-1].startswith('terminal_survivor '), 'missing survivor')
        elif row.startswith('terminal_flash '):
            call, result = row.split(' = ')
            f = list(map(int, call.split()[1:]))
            short = f[5] > f[3] + f[9]
            require(result != 'panic' and short == (result == 'err'), 'flash surplus guard')
            counts['cash_short' if short else 'cash_ok'] += 1
        elif row.startswith('terminal_survivor '):
            route, claim = survivor(row)
            counts[['keep', 'rebuild', 'flash'][route]] += 1
            require(lines[k+1].startswith('terminal_close '), 'unpaired survivor')
            close = lines[k+1].split(' = ')[0].split()[1:]
            require(int(close[5]) == claim, 'target claim differs from the original quote')
            if route == 2:
                block = []
                for other in lines[k+2:k+7]:
                    if other.startswith('terminal_survivor '):
                        break
                    if other.startswith('terminal_flash '):
                        block.append(other)
                require(len(block) == 1, 'missing or ambiguous flash companion')
                args, result = block[0].split(' = ')
                f = args.split()[1:]
                require(close[:5] == f[:5] and close[6] == f[5] and result not in {'err', 'panic'},
                        'unmatched flash helper')
    return counts


def key(row):
    # Trade hedge data is planned on error and actual on success. Match
    # everything up to and including both quote rounding fields.
    args = row.split(' = ')[0].split()
    return args[:44] if args[0] == 'position_trade' else args


def main(old, WORK=WORK):
    old = old.resolve()
    frozen = json.loads((old / 'evidence.json').read_text())
    require(frozen['head'] == '0827da582ec45cc1174a26f9f5874765da619f35', 'wrong baseline')
    with (old.parent / 'fv-settlements/cases.csv').open(encoding='utf-8', newline='') as f:
        cases = list(csv.DictReader(f))
    require(len(cases) == len({r['sha256'] for r in cases}) == 19, 'settlement registry')
    counts, _, files, _ = scan(WORK, historical=(WORK/'candidate.json').read_bytes())
    totals, refuses = differential(WORK, counts)
    require(len(files) == 132 and set(files) == set(frozen['vectors']), 'file set changed')
    old_ref = json.loads((old / 'refusals.json').read_text())
    expected = Counter(call for group in old_ref.values() for call in group['calls'])
    reviewed = json.loads((old.parents[1] / 'formal/closeout-baseline.json').read_text())
    require({n: fingerprint(r['calls']) for n, r in old_ref.items()} ==
            {n: {k: v[k] for k in ('count', 'sha256')} for n, v in reviewed['refusals'].items()},
            'old refusal registry changed')
    require(digest(json.dumps(frozen['vectors'], sort_keys=True).encode()) == reviewed['corpus_sha256'],
            'old corpus manifest changed')
    routes, changed, matched = Counter(), {}, []
    for ident, sha in sorted(files.items()):
        prev = (old / ident).read_bytes()
        require(digest(prev) == frozen['vectors'][ident], f'old evidence changed in {ident}')
        seed, name = ident.split('/')
        if sha != digest(prev):
            require(name == 'terminal.txt' or (name == 'positions.txt' and seed in {'seed2','seed3'}),
                    f'unexpected change in {ident}')
            changed[ident] = dict(before=digest(prev), after=sha)
        if name not in {'terminal.txt', 'positions.txt'}:
            continue
        original = prev.decode().splitlines()
        current = (WORK / ident).read_text().splitlines()
        if name == 'terminal.txt':
            require(original == [r for r in current if not r.startswith('terminal_survivor ')],
                    'existing terminal outcomes changed')
            routes.update(terminal(current))
        for case in cases:
            if ident != 'seed' + case['seed'] + '/' + case['file']:
                continue
            coord = int(case['seed']), int(case['line'])
            before = original[coord[1]-1]
            require(digest(before.encode()) == case['sha256'] and expected[ident+' '+before] == 1,
                    f'old refusal identity {coord}')
            call = key(before)
            hits = [(i,r) for i,r in enumerate(current, 1) if key(r) == call]
            require(len(hits) == 1, f'non-unique fixture {coord}')
            line, after = hits[0]
            if coord in FIXED:
                require(case['cause'] == FIXED[coord] and after.split(' = ')[1] not in {'err','panic'},
                        f'expected repair {coord}')
                expected[ident+' '+before] -= 1
                verdict = 'settles'
            else:
                require(after == before, f'unexpected refusal change {coord}')
                verdict = 'cash guard' if case['family'] == 'terminal_flash' else 'inventory or book guard'
            matched.append(dict(seed=case['seed'], file=name, old_line=coord[1], new_line=line,
                                family=case['family'], old_error=case['error'], cause=case['cause'],
                                outcome=verdict, before=case['sha256'], after=digest(after.encode())))
    require(len(matched) == 19 and sum(r['outcome'] == 'settles' for r in matched) == 3, 'repair count')
    require(Counter(r['outcome'] for r in matched) ==
            Counter({'cash guard': 9, 'inventory or book guard': 7, 'settles': 3}), 'case groups')
    actual = Counter(row for rows in refuses.values() for row in rows)
    require(actual == +expected and sum(actual.values()) == 50, 'new or missing Rust-only refusal')
    require(routes == Counter(keep=2805, rebuild=181, flash=81, cash_ok=3063, cash_short=9), 'route count')
    with (WORK/'cases.csv').open('w', newline='', encoding='utf-8') as f:
        writer = csv.DictWriter(f, fieldnames=matched[0].keys())
        writer.writeheader()
        writer.writerows(matched)
    result = dict(previous=frozen['head'], changed=changed, identical=len(files)-len(changed),
                  rows=sum(counts.values()), decisions=sum(totals.values(), Counter()),
                  settlements=Counter(r['outcome'] for r in matched), routes=routes,
                  refusals={k:len(v) for k,v in refuses.items()})
    save(WORK/'replay-review.json', result)
    print(json.dumps({k:v for k,v in result.items() if k != 'changed'}, indent=2))


if __name__ == '__main__':
    main(Path(sys.argv[1]), Path(sys.argv[2]) if len(sys.argv) > 2 else WORK)
