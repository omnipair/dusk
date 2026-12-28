"""Local measurements accompanying closeout.py. No program or vector writes."""
import argparse
from collections import Counter
from fractions import Fraction
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]


def harnesses(work):
    report = (ROOT / 'docs/FORMAL_VERIFICATION.md').read_text(encoding='utf-8')
    documented = {}
    for line in report.splitlines():
        if '| full |' in line or '| narrowed |' in line:
            name, code, domain, stubs = [cell.strip(' \x60') for cell in line.split('|')[1:5]]
            documented[name] = dict(code=code, domain=domain, contract_stubs=stubs)
    result = {}
    for line in (work / 'kani.tsv').read_text().splitlines():
        name, verdict, seconds = line.split('\t')
        if name in result or verdict != 'verified':
            raise ValueError(line)
        result[name] = dict(**documented[name], seconds=float(seconds), verdict=verdict)
    if set(result) != set(documented) or not result:
        raise ValueError('Kani coverage changed. Reconcile documentation and source.')
    for src in (ROOT / 'programs/dusk/src/tests/kani').glob('*.rs'):
        text = src.read_text(encoding='utf-8')
        for match in re.finditer(r'\bfn (\w+)\(\)\s*\{', text):
            name = match[1]
            if name not in result:
                continue
            start = text.rfind('dusk_proof!', 0, match.start())
            body = text[match.end():].split('\n    }', 1)[0]
            attributes = text[max(0, start):match.start()]
            result[name].update(source=f'{src.name}:{text[:match.start()].count(chr(10))+1}',
                local_assumptions=re.findall(r'kani::assume\((.*?)\);', body, re.S),
                unwind=re.findall(r'kani::unwind\((\d+)\)', attributes))
    return result


def entry_values(work, expected=5764):
    """Recompute the precise NAV at the observed book, with exact fractions.
    Keep the indexed whole-atom obligation. Measure valuation, not P&L."""
    count = Counter()
    peaks = Counter()
    for seed in range(1, 5):
        with (work / f'seed{seed}/hlp.txt').open() as stream:
            for line in stream:
                if not line.startswith('entry_v2 '):
                    continue
                raw, result = line.split(' = ')
                args = list(map(int, raw.split()[1:]))
                side, price, unit, other, parts = args[:5]
                deposit, rounding, left = args[5], args[8], args[9]
                premium, backing, before, after, _, _ = map(int, result.split())
                if not (len(args) == 26 and side in (0,1) and min(unit, other, parts, price) > 0):
                    raise ValueError('bad entry dimensions')
                if backing + premium + rounding != deposit:
                    raise ValueError('unbalanced entry')
                count['entries'] += 1
                factor = Fraction(price, 10**18) if side else Fraction(10**18, price)
                count['subatom_condition_met'] += int(3 + factor <= unit * parts)
                for tag, start, observed in [('before',14,before), ('after',20,after)]:
                    own, opp, total, shares, debt, index = args[start:start+6]
                    ratio = Fraction(shares, total)
                    owed = (debt*index // 10**9) * other * parts * factor
                    x = own * unit * parts * ratio
                    y = opp * other * parts * ratio
                    credit = (left if start == 20 else 0) * unit * parts
                    model = int(x) + int(int(y) * factor) + (-owed // 1) + credit
                    if model != observed:
                        raise ValueError('entry NAV mismatch')
                    error = x + y*factor - owed + credit - observed
                    if not (0 <= error < 3 + factor):
                        raise ValueError('entry valuation outside four floor/ceiling budgets')
                    peak = error / (unit * parts)
                    count[tag + '_above_target_atom'] += int(peak > 1)
                    peaks[tag] = max(peaks[tag], peak)
                count['below_backing'] += int(after - before < backing * unit * parts)
                count['at_backing'] += int(after - before == backing * unit * parts)
                count['above_backing'] += int(after - before > backing * unit * parts)
    if count['entries'] != expected:
        raise ValueError('missing precise NAV recordings')
    return dict(count, max_error_atoms={k:str(v) for k,v in peaks.items()},
                approximate={k:float(v) for k,v in peaks.items()})


def rounding(work):
    # A floor on the opposite claim discards exactly (O*h mod S)/S NAD.
    # Compare its value to the target scale. This is one contribution to
    # valuation error. It is not an estimate of net loss or trade reimbursement.
    n = Counter()
    worst = Fraction()
    for seed in range(1, 5):
        with (work / f'seed{seed}/hlp.txt').open() as stream:
            for line in stream:
                if not line.startswith('entry_v2 '):
                    continue
                args = list(map(int, line.split(' = ')[0].split()[1:]))
                side, mark, unit, other = args[:4]
                numerator, denominator = (mark, 10**18) if side else (10**18, mark)
                for tag, start in [('before',14), ('after',20)]:
                    _, opposite, total, shares, _, _ = args[start:start+6]
                    residual = (opposite * other * shares) % total
                    target = Fraction(residual * numerator, total * denominator)
                    n[tag] += 1
                    n[tag + '_over_three_target_units'] += int(target > 3)
                    n[tag + '_over_target_atom_plus_three_units'] += int(target > unit + 3)
                    worst = max(worst, target / unit)
    if n['before'] == 0:
        raise ValueError('missing entry observations')
    return dict(n, maximum_in_target_atoms=str(worst), maximum_approx=float(worst))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, nargs="?", default=ROOT / "target/fv")
    parser.add_argument("--v12", action="store_true", help="expect the V12 repeat-deposit count")
    args = parser.parse_args()
    folder = args.folder.resolve()
    rows = harnesses(folder)
    measured = rounding(folder)
    precise = entry_values(folder, expected=5772 if args.v12 else 5764)
    print(json.dumps(measured, indent=2))
    print(json.dumps(precise, indent=2))
    print(len(rows), 'Kani results,', sum('source' in item for item in rows.values()), 'mapped to source')
    (folder / 'observations.json').write_text(json.dumps(dict(kani=rows, rounding=measured, precise_nav=precise), indent=2))
