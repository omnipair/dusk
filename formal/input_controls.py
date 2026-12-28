"""Counterfactual input checks for the v2 comparison boundary. No corpus writes."""
import re
import subprocess
import sys
from pathlib import Path

from closeout import MODEL, ROOT, save

WORK = ROOT / 'target/fv'


def controls():
    cases = {}
    for filename in ('leverage', 'deposit', 'rescue', 'terminal', 'positions', 'center'):
        with (WORK / f'seed1/{filename}.txt').open() as stream:
            for line in stream:
                call, result = line.strip().split(' = ')
                tag, *fields = call.split()
                if result in ('err', 'panic') or tag not in (
                        'admission_v2', 'withdraw_liquidity_v2', 'seed_compound_v2', 'rescue_v2', 'terminal_survivor',
                        'terminal_flash', 'recovery_settled', 'position_trade', 'guided_reshape'):
                    continue
                args = list(map(int, fields))

                def change(label, index, value):
                    if label in cases or args[index] == value:
                        return
                    bad = fields.copy()
                    bad[index] = str(value)
                    cases[label] = (line.strip(), f"{tag} {' '.join(bad)} = {result}")

                if tag == 'guided_reshape':
                    change('missing bound reference', 18, 0)
                    change('invalid adjustment cap', 20, 0)
                if tag == 'terminal_flash' and args[3]+args[9]+1 < 2**64:
                    change('surplus exceeds cash', 5, args[3]+args[9]+1)
                if tag in ('position_trade', 'recovery_settled'):
                    start = 50 if tag == 'position_trade' else 11
                    x,y,s,b,q,by,qx,mask,xp,xn,yp,yn = args[start:start+12]
                    if s and x and y and b + q:
                        change(tag + ' insolvent inventory', start+6, x * 4 + 1)
                        if mask:
                            change('frozen offset consumes inventory', start+9, xp + x * 4 + 1)
                if tag == 'position_trade' and args[64] and args[70] == 0:
                    change('book liability exceeds reserve', 68, args[62] * 4 + 1)
                if tag == 'terminal_survivor' and result.split()[0] == '1':
                    # On an observed rebuild each of these changes a decision
                    # or a claim, even though the result fields are untouched.
                    change('existing wind-down', 0, 1)
                    change('unavailable integrated book', 2, 0)
                    change('survivor already frozen', 12, 1)
                    change('closed claim changes', 4, args[4] + args[6])
                    change('borrowed leg within one atom', 11, args[7] * args[10] // args[9])
                if tag == 'admission_v2':
                    exposure, rate, cap, admitted, settlement = (args[i] for i in (1, 4, 5, 11, 12))
                    aggregate = exposure - min(cap, (exposure * rate + 9999) // 10000)
                    change('one fee on aggregate exposure', 13, (aggregate * settlement + admitted - 1) // admitted)
                    change('other sale credit', 15, args[15] + 1)
                if tag == 'withdraw_liquidity_v2' and args[2] == args[3]:
                    change('full withdrawal leaving base credit', 6, 1)
                    change('full withdrawal leaving quote credit', 7, 1)
                if tag == 'seed_compound_v2':
                    if not args[-1] and not args[-2]:
                        change('initialized with zero EMA', -1, 1)
                    if args[-1]:
                        change('initialized with zero spot', 0, 0)
                if tag == 'rescue_v2' and args[6]:
                    change('wrong EMA read', 9, args[9] + 1)
                    if args[-5] == 0:
                        change('base lag above band', -2, 1)
                        change('reciprocal below band', -1, 1)
                    else:
                        # Hold both base checks fixed. Update both copies of the symmetric quote EMA.
                        label = 'quote vault also needs quote band'
                        if label not in cases:
                            bad = fields.copy()
                            bad[-3] = bad[9] = str(args[-1] * 101 // 100 + 1)
                            cases[label] = (line.strip(), f"{tag} {' '.join(bad)} = {result}")
    return cases


def main():
    cases = controls()
    if len(cases) != 22:
        raise ValueError(f'missing input controls: {list(cases)}')
    for mutated in (False, True):
        path = WORK / f'input-control-{int(mutated)}.txt'
        rows = [pair[int(mutated)] for pair in cases.values()]
        path.write_text('\n'.join(rows) + '\n', encoding='utf-8')
        proc = subprocess.run(['lake', 'env', 'lean', '--run', 'Differential.lean', '--all', str(path)],
                              cwd=MODEL, capture_output=True, encoding='utf-8')
        (WORK / f'input-control-{int(mutated)}.log').write_text(proc.stdout + proc.stderr, encoding='utf-8')
        failures = re.findall(r'^FAILED (.*)$', proc.stdout, re.M)
        matched = sum(int(n) for n in re.findall(r'^\w+: (\d+) equal', proc.stdout, re.M))
        expected = rows if mutated else []
        if proc.returncode != int(mutated) or sorted(failures) != sorted(expected) or matched != len(rows)-len(expected):
            raise ValueError(f'unexpected control result, see {path.with_suffix(".log")}')
    save(WORK / 'input-control.json', dict(detected=list(cases)))
    print('Detected all', len(cases), 'input changes after checking the unmodified controls.')


if __name__ == '__main__':
    if len(sys.argv) > 1:
        WORK = Path(sys.argv[1]).resolve()
    main()
