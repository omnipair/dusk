"""Reconcile the full four-seed corpus against the last 50 Rust-only calls.
Run after record and compare. The prior snapshot is in target/fv/prior by default.
"""
from collections import Counter
import csv
from itertools import zip_longest
import json
from pathlib import Path
import subprocess
import sys

from closeout import ROOT, MODEL, digest, differential, fingerprint, save, scan

WORK = ROOT / 'target/fv'
BASE = '5787e179384c8b9e9ba57f40a64926d5235b48ec63f971bd524ad730e84240e4'


def require(ok, message):
    if not ok:
        raise ValueError(message)


def original(row):
    call, result = row.split(' = ')
    kind, *fields = call.split()
    if kind == 'solve':
        del fields[5]
    elif kind == 'guided_reshape':
        require(len(fields) == 21, kind)
        fields = fields[:18]
    elif kind == 'position_trade':
        require(len(fields) == 73, kind)
        fields = fields[:50]
    elif kind == 'recovery_settled':
        require(len(fields) == 23, kind)
        fields = fields[:11]
    return ' '.join([kind] + fields) + ' = ' + result


def decision(kind, a, curve, accepted):
    if kind == 'solve':
        require(len(a) == 18 and curve, 'missing search trace or curve')
        return ['search', str(int(accepted)), *a, *curve]
    if kind == 'guided_reshape':
        return ['guided', *a[:6], *a[18:]]
    if kind == 'terminal_flash':
        return ['flash', a[3], a[5], a[9]]
    if kind == 'position_trade' and int(a[64]):
        return ['book', *a[62:]]
    require(kind in ('position_trade', 'recovery_settled'), kind)
    return ['inventory', *(a[50:62] if kind == 'position_trade' else a[11:])]


def main(old):
    frozen = (old / 'candidate.json').read_bytes()
    require(digest(frozen) == BASE, 'unrecognized old candidate')
    previous = json.loads(frozen)
    registry = json.loads((old / 'refusals.json').read_bytes())
    targets = Counter()
    for family, spec in previous['refusals'].items():
        rows = registry[family]['calls']
        require(fingerprint(rows) == {k:spec[k] for k in ('count','sha256')}, family)
        targets.update(rows)
    require(sum(targets.values()) == 50, 'missing original cases')
    counts, panics, files, _ = scan(WORK)
    totals, refuses = differential(WORK, counts)
    require(not refuses, 'Rust-only decisions remain')
    require({k:fingerprint(v) for k,v in panics.items()} == previous['panics'], 'panic drift')
    prior = json.loads((old/'evidence.json').read_bytes())['vectors']
    require(digest(json.dumps(prior,sort_keys=True).encode()) == previous['corpus_sha256'], 'old vectors')
    require(sorted(files) == sorted(prior) == previous['files'], 'file set drift')
    manifest, checks, modified = [], [], []
    for rel in sorted(prior):
        require(digest((old/rel).read_bytes()) == prior[rel], rel)
        if files[rel] == prior[rel]:
            continue
        modified.append(rel)
        curve = None
        with (old/rel).open() as f, (WORK/rel).open() as g:
            for index, (before, after) in enumerate(zip_longest(f,g),1):
                require(before and after and original(after.rstrip()) == before.rstrip(), f'row drift {rel}:{index}')
                kind, *fields = after.split(' = ')[0].split()
                if kind == 'curve':
                    curve = fields
                key = rel + ' ' + before.rstrip()
                control = kind == 'solve' and len(fields) == 18 and after.split(' = ')[1].strip() not in ('err','panic')
                if not control and not targets[key]:
                    continue
                if not control:
                    targets[key] -= 1
                checks.append(' '.join(decision(kind, fields, curve, control)))
                manifest.append(dict(file=rel, line=index, family=kind, previous='success' if control else 'Rust only',
                                     original_sha256=digest(before.rstrip().encode()), current_sha256=digest(after.rstrip().encode())))
    require(not +targets and len(checks)==58 and len(modified)==16, 'unmatched calls or files')
    sample = WORK/'decision-controls.txt'
    sample.write_text('\n'.join(checks)+'\n',encoding='utf-8')
    result = subprocess.run(['lake','env','lean','--run','CheckDecisions.lean',str(sample)],
                            cwd=MODEL, capture_output=True, encoding='utf-8')
    (WORK/'decision-controls.log').write_text(result.stdout+result.stderr,encoding='utf-8')
    labels = [l[8:] for l in result.stdout.splitlines() if l.startswith('checked ')]
    expect = {'iteration exhaustion':23, 'last-round success':8, 'uncertified positive mark':11,
              'ordinary inventory':4, 'frozen inventory':1, 'negative ordinary book':2, 'surplus exceeds cash':9}
    require(result.returncode==0 and Counter(labels)==expect, 'decision check failed, see decision-controls.log')
    for row, label in zip(manifest, labels):
        row['reason'] = label
    with (WORK/'decisions.csv').open('w',newline='',encoding='utf8') as f:
        writer = csv.DictWriter(f,fieldnames=manifest[0].keys())
        writer.writeheader()
        writer.writerows(manifest)
    summary = dict(rows=sum(counts.values()), compared=sum(totals.values(),Counter()), reasons=expect,
                   unchanged_files=len(files)-len(modified), augmented_files=modified, rust_only=0,
                   corpus=digest(json.dumps(files,sort_keys=True).encode()), original=previous['corpus_sha256'],
                   cases=digest((WORK/'decisions.csv').read_bytes()), trace=digest(sample.read_bytes()))
    save(WORK/'decisions.json',summary)
    print(json.dumps(summary,indent=2))


if __name__=='__main__':
    main(Path(sys.argv[1]) if len(sys.argv)>1 else WORK/'prior')
