"""Join the built plan to an independently observed post-application book."""
from pathlib import Path
from collections import Counter
from fractions import Fraction
from math import ceil
import json
from settlement_counts import rescue, settle, NAD, ONE


def check(work):
    totals = Counter()
    for seed in range(1,5):
        for source in ('hlp','terminal','positions','rescue'):
            prefix = work/f'seed{seed}'
            with (prefix/f'{source}-installed.tsv').open() as stream:
                by_line = {}
                for row in stream:
                    number, *fields = row.split()
                    if int(number) in by_line:
                        raise ValueError('duplicate install')
                    by_line[int(number)] = fields
            with (prefix/f'{source}.txt').open() as stream:
                for number,row in enumerate(stream,1):
                    if not row.startswith(('settled ', 'rebuilt ', 'rescue_settled_v2 ')):
                        continue
                    pre, result = row.split(' = ')
                    if result.strip() == 'err':
                        continue
                    family, *args = pre.split()
                    a, out = list(map(int,args)), list(map(int,result.split()))
                    if family == 'rescue_settled_v2':
                        a,out = rescue(a,out)
                    actual = by_line.pop(number)
                    event = (source,seed,number)
                    totals['plans'] += 1
                    if actual[0] == 'err':
                        totals['refused'] += 1
                        continue
                    post = list(map(int,actual))
                    if len(post) != 26:
                        raise ValueError(('snapshot',event))
                    supply = a[4]+sum(out[i] for i in (0,1) if not a[14] & (1<<i))
                    for i in (0,1):
                        offset = i*13
                        live,funding,deficit,credited,unpaid,reserve,total,shares,ds,principal,index,pending,cash = post[offset:offset+13]
                        if reserve != max(0,live+funding+deficit-credited-unpaid):
                            raise ValueError(('identity',event))
                        if (total,shares,ds,index) != (supply,out[i],out[2+2*i],a[7+i]):
                            raise ValueError(('installed state',event))
                        if not a[14] & (1<<i) and principal != out[3+2*i]:
                            raise ValueError(('principal',event))
                        totals['axes_changed'] += int(reserve!=out[8+i])
                        if a[14] & (1<<i) or not a[2+i]:
                            continue
                        j = 1-i
                        denom = a[5+j]
                        debt = ds*post[j*13+10]//NAD
                        if debt != out[3+2*i]:
                            raise ValueError(('debt',event))
                        ratio = Fraction(a[9],ONE) if i else Fraction(ONE,a[9])
                        _,_,held = settle(a[i],a[j],a[2+i],a[4],a[5+i],denom,
                            a[7+j],ratio,*a[10+2*i:12+2*i])
                        if held:
                            totals['forfeitures'] += 1
                            totals['cash_below_forfeit'] += int(cash < held)
                        def bucket(amount):
                            difference = debt - amount*shares//supply
                            limit = min(2**64-1,ceil(Fraction(amount,supply))+ceil(Fraction(post[13*j+10],NAD)))
                            if abs(difference) <= limit:
                                return 'within'
                            return 'debt' if difference > 0 else 'claim'
                        old,new = bucket(out[8+j]),bucket(post[13*j+5])
                        totals[old+'_to_'+new] += 1
                        if new != 'within':
                            totals['installed_'+family+'_'+new] += 1
                            totals['installed_'+source+'_'+new] += 1
                            totals[new+'_on_both'] += int(bool(out[0] and out[1]))
                            totals[new+'_with_forfeit'] += int(held>0)
                            local = a[j]*shares//(a[4]*denom)
                            limit = min(2**64-1,ceil(Fraction(post[13*j+5],supply))+ceil(Fraction(post[13*j+10],NAD)))
                            totals[new+'_outside_on_old_basis'] += int((debt-local if new=='debt' else local-debt)>limit)
                            totals[new+'_changed_borrowed_reserve'] += int(post[13*j+5]!=out[8+j])
                            if old != new:
                                totals['crossed_with_equal_share_allowance'] += int(
                                    ceil(Fraction(post[13*j+5],supply)) == ceil(Fraction(out[8+j],supply)))
                                totals['crossed_with_one_atom'] += int(abs(post[13*j+5]-out[8+j])==1)
            if by_line:
                raise ValueError('unmatched installs')
    return dict(totals)


if __name__ == '__main__':
    import sys
    print(json.dumps(check(Path(sys.argv[1])), indent=2, sort_keys=True))
