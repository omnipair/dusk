"""Compare the frozen four-seed v1 evidence to the v2 recorder, including repetitions.
Usage: python formal/review_replay.py [path/to/v1/evidence-directory]
Historical comparison on 0827da58 only. For the newer settlement pass,
use review_settlements.py after verify_local.py record and compare.
"""
from collections import Counter
from itertools import zip_longest
from pathlib import Path
import json
import re
import sys

from closeout import ROOT, differential, digest, save, scan

WORK = ROOT / 'target/fv'
EXTRA = {'withdraw_liquidity': 2, 'rescue': 5, 'seed_compound': 1, 'admission': 0}


def require(ok, why):
    if not ok:
        raise ValueError(why)


def sale(args, updated):
    own, exposure, _, _, rate, cap, _, _, _, _, _, admitted, settlement, both, _, rest, _ = args
    net = lambda x: x - min(cap, (x * rate + 9999) // 10000)
    scaled = lambda c: (c * settlement + admitted - 1) // admitted
    other = net(exposure - own)
    require(0 <= own <= exposure and 0 < admitted and 0 < settlement, 'invalid sale')
    joint = net(own) + other
    require(both == scaled(joint if updated else net(exposure)) and rest == scaled(other),
            'sale credit does not match transfer schedule')
    return net(exposure) - joint


def band(sym, own, other):
    high = own * 101 // 100
    product = sym * other // 10**18
    return (min(sym, own, other) > 0 and max(high, product) < 2**128 and
            sym <= high and product * 101 >= 100 * 10**18)


def classify(name, args):
    if name == 'admission':
        return f'split fee difference {sale(args, True)}'
    if name == 'withdraw_liquidity':
        require(args[2] == args[3] and any(args[-2:]), 'withdrawal guard')
        return 'full exit with outstanding credit'
    if name == 'rescue':
        side, b, q, bd, qd = args[-5:]
        require(args[6] == 1 and not (band(b, bd, qd) and (side == 0 or band(q, qd, bd))), 'EMA guard')
        return 'frozen rescue outside EMA band'
    if name in ('deposit', 'seed_compound'):
        require((not args[0] and any(args[6:8])) or
                (name == 'seed_compound' and args[-1] and not min(args[0], args[-2])), 'price guard')
        return 'zero price'
    return name


def review(old, work):
    rows = json.loads((old / 'refusals.json').read_text())
    previous = Counter(r for item in rows.values() for r in item['calls'])
    before = json.loads((old / 'evidence.json').read_text())
    files = before['vectors']
    for name in ('final-diff.log', 'final-diffnew.log'):
        require(digest((old / name).read_bytes()) == before['logs'][name], 'old comparison log drift')
    old_details = Counter()
    for name in ('final-diff.log', 'final-diffnew.log'):
        for line in (old / name).read_text(encoding='utf-8').splitlines():
            if line.startswith('== '):
                rel = '/'.join(line[3:].replace('\\', '/').split('/')[-2:])
            elif line.startswith('rejected by the program only: '):
                old_details[rel + ' ' + line.split(': ', 1)[1]] += 1
    require(old_details == previous, 'old refusal list does not match audited logs')
    require(sorted(files) == sorted(p.relative_to(work).as_posix() for p in work.glob('seed[1-4]/*.txt')),
            'different file sets')
    migrated, reasons, diagnoses, edits = Counter(), Counter(), Counter(), Counter()
    total = 0
    for rel in sorted(files):
        a, b = old / rel, work / rel
        require(digest(a.read_bytes()) == files[rel], f'baseline drift {rel}')
        errors = {}
        if b.name == 'positions.txt':
            for line in b.with_name('trade-errors.tsv').read_text().splitlines():
                n, detail = line.split('\t', 1)
                require(int(n) not in errors, 'duplicate diagnostic')
                errors[int(n)] = detail
        with a.open('rb') as left, b.open('rb') as right:
            for n, (x, y) in enumerate(zip_longest(left, right), 1):
                total += 1
                require(x and y, f'length mismatch {rel}:{n}')
                tag = x.split(b' ', 1)[0].decode()
                if tag in EXTRA:
                    lhs, output = x.split(b' = ')
                    rhs, result = y.split(b' = ')
                    oldargs, args = lhs.split()[1:], rhs.split()[1:]
                    valid = (result == output and rhs.split()[0].decode() == tag + '_v2'
                             and len(args) == len(oldargs) + EXTRA[tag])
                    if tag == 'admission':
                        valid &= args[:13] == oldargs[:13] and args[15:] == oldargs[15:]
                        sale(list(map(int, oldargs)), False)
                        sale(list(map(int, args)), True)
                    else:
                        valid &= args[:len(oldargs)] == oldargs
                    require(valid, f'input or outcome changed {rel}:{n}')
                    edits[tag] += 1
                else:
                    require(x == y, f'unexpected change {rel}:{n}')
                if not x.endswith(b' = err\n'):
                    continue
                if tag == 'position_trade':
                    err = errors.pop(n)
                key = rel + ' ' + x.decode().strip()
                if previous[key]:
                    previous[key] -= 1
                    migrated[rel + ' ' + y.decode().strip()] += 1
                    reasons[classify(tag, list(map(int, y.split(b' = ')[0].split()[1:])))] += 1
                    if tag == 'position_trade':
                        diagnoses[re.search(r'error_name: "(\w+)"', err)[1]] += 1
        require(not errors, f'unmatched diagnostics {rel}')
    require(not +previous, 'missing prior refusals')
    summary = dict(rows=total, files=len(files), migrated=edits, prior=reasons, trade_errors=diagnoses)
    totals, refuses = differential(work, scan(work)[0])
    require(set(totals) == set(before['totals']), 'different seed coverage')
    for group, counts in totals.items():
        prior = Counter(before['totals'][group])
        require(all(counts[k] == prior[k] for k in ('equal', 'outside')), 'changed agreement counts')
        require(prior['rust_only'] - counts['rust_only'] == counts['both'] - prior['both'],
                'asymmetric refusals did not become mutual rejections')
    current = Counter(row for group in refuses.values() for row in group)
    require(not current - migrated, 'new Rust-only refusal')
    summary['remaining'] = Counter(k.split()[1] for k in current.elements())
    summary['resolved'] = sum((migrated - current).values())
    save(work / 'replay-review.json', summary)
    return summary


if __name__ == '__main__':
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else WORK.with_name('fv-prev')
    print(json.dumps(review(folder, WORK), indent=2))
