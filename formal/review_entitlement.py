"""Compare matching source-bound captures from the deposit and install recorders."""
from pathlib import Path
import hashlib
import json
import sys
from entry_entitlement import entitlement
from installed_books import check
from settlement_counts import replay

def validate(current, previous):
    captures = json.loads((previous/'evidence.json').read_bytes())['vectors']
    files = {f.relative_to(current).as_posix():hashlib.sha256(f.read_bytes()).hexdigest()
             for f in current.glob('seed[1-4]/*.txt')}
    if not captures or files != captures:
        raise ValueError('recorded inputs or outputs changed, compare the two sets separately')
    plans = replay(current)
    observed = check(current)
    entries = entitlement(current, legacy=True)
    if (observed['plans'] != plans['rebuilt'] + plans['settled'] + plans['rescue_settled_v2']
        or observed.get('refused') or observed['claim_to_claim'] != plans['claim_above_allowance']
        or observed['debt_to_debt'] != plans['debt_above_allowance']
        or sum(v for k,v in observed.items() if '_to_' in k) != plans['gap_checks']
        or observed['forfeitures'] != plans['retained_positive']):
        raise ValueError('observed population did not reconcile with the original plans')
    for i in range(1,5):
        for name in ('hlp','terminal','positions','rescue'):
            path = Path(f'seed{i}/{name}-installed.tsv')
            if (current/path).read_bytes() != (previous/'original-plans'/path).read_bytes():
                raise ValueError(f'original vs current installed capture mismatch: {path}')
    return dict(sha256_matched_files=len(files),installed=observed,entries=entries,plans=plans)

if __name__ == '__main__':
    data = validate(Path(sys.argv[1]),Path(sys.argv[2]))
    print(json.dumps(data,sort_keys=True,indent=2))
