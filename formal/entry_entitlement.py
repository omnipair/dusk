"""Fixed-snapshot hLP mint check in units of target atoms.
The exact benchmark keeps the integer debt and mark in the records.
It measures share value before redemption, not tokens received.
"""
from fractions import Fraction as Q
from math import ceil
from pathlib import Path
from collections import Counter
import json


def entitlement(work, *, legacy=False):
    counts = Counter()
    peaks = Counter()
    for seed in range(1,5):
        with (work/f'seed{seed}/hlp.txt').open() as rows:
            for row in rows:
                if not row.startswith('entry_v2 '):
                    continue
                pre, result = row.split(' = ')
                args = list(map(int,pre.split()[1:]))
                side,price,unit,other,parts,deposit,_,_,charge,left,live,supply,bf,qf = args[:14]
                premium,backing,before,after,fees,mint = map(int,result.split())
                if not (0 < live <= supply and 0 < mint and 0 < parts and 0 < unit
                        and before > 0 and after > before and deposit == premium+backing+charge):
                    raise ValueError('invalid entry')
                factor = Q(price,10**18) if side else Q(10**18,price)
                value, upper = [], []
                scale = unit*parts
                for i in (14,20):
                    a,b,total,held,debt,index = args[i:i+6]
                    claim = (a*unit+b*other*factor)*Q(held,total)
                    owed = (debt*index//10**9)*other*factor
                    value.append((claim-owed)/unit)
                    prop = Q(held,total)
                    high = ceil(a*scale*prop) + ceil(ceil(b*other*parts*prop)*factor) - int(owed*parts)
                    if not 0 <= high - value[-1]*scale < 3 + factor:
                        raise ValueError('upper NAV did not bracket the exact value')
                    upper.append(high)
                own_fee,other_fee = (qf,bf) if side else (bf,qf)
                pending = own_fee + other_fee*other*factor/unit
                if int(pending*unit) != fees:
                    raise ValueError('wrong fees')
                if legacy:
                    delta = min(after-before, backing*scale)
                    denom = after-delta+parts*ceil(Q(fees*supply,live))
                    expected = delta*supply//denom
                else:
                    delta = min(after-upper[0], backing*scale)
                    wait = ceil(pending*scale)
                    extra, burned = left*scale, supply-live
                    pooled = wait+extra
                    cost = upper[1]+pooled-delta
                    if delta <= 0 or cost <= 0 or after > (value[1]+left)*scale or before > value[0]*scale:
                        raise ValueError('nonpositive credit or invalid NAV lower bound')
                    if not burned or not pooled:
                        expected = delta*supply//cost
                    else:
                        expected = 0
                        for _ in range(3):
                            ratio = Q(expected,live+expected)
                            x = ceil(ceil(pooled*ratio)*ratio)
                            c = ceil(Q(pooled*burned,live+expected))
                            old = after-upper[0]+(extra-x)*burned//live
                            new = delta-ceil(Q(x*burned,supply))
                            old_price = upper[0]+ceil(Q(wait*supply,live))+ceil(Q(c*supply,live+expected))
                            new_price = cost+ceil(Q(c*live,live+expected))
                            expected = max(expected,min(old*supply//old_price,new*supply//new_price))
                if mint != expected:
                    raise ValueError('mint mismatch')
                def credit(v, f):
                    return v*Q(mint,supply+mint) + f*Q(mint,live+mint)
                modeled = credit(Q(after,scale),Q(fees,unit))
                if modeled > Q(delta,scale):
                    raise ValueError('modeled entrant exceeds credit')
                v0,v1 = value[0],value[1]+left
                exact = credit(v1, pending)
                # Growth credits use live receipts, unlike the principal.
                # Keep the first comparison against the exact analogue of the
                # existing mint model as well as a separate live-holder check.
                live_before = v0*Q(live,supply) + pending
                live_after = value[1]*Q(live,supply+mint) + (pending+left)*Q(live,live+mint)
                live_loss = live_before-live_after
                entrant = credit(value[1], pending + left)
                if not legacy and (live_loss > 0 or entrant*scale > delta):
                    raise ValueError(('live or entrant limit violated', seed,live_loss,entrant,delta))
                counts['live_value_down'] += int(live_loss>0)
                counts['live_down_at_least_100k'] += int(live_loss>0 and mint>=100000)
                counts['live_down_no_burn'] += int(live_loss>0 and supply==live)
                counts['live_down_no_fee'] += int(live_loss>0 and pending==0)
                counts['live_down_no_burn_minimum'] += int(live_loss>0 and mint>=100000 and supply==live)
                counts['live_down_no_burn_over_atom'] += int(live_loss>1 and supply==live)
                counts['live_down_no_burn_no_fee'] += int(live_loss>0 and supply==live and pending==0)
                # Cross-multiplied version of EntryCheck.live_iff. Re-evaluate
                # the measured split without dividing holder shares.
                lhs = (live*v0 + pending*supply)*(supply+mint)*(live+mint)
                rhs = supply*live*(value[1]*(live+mint) + (pending+left)*(supply+mint))
                if (lhs > rhs) != (live_loss > 0):
                    raise ValueError('live comparison')
                # Grouping former receipts with live ones is a different metric.
                burned_change = (supply-live)*(value[1]/(supply+mint)-v0/supply)
                if v1 - v0 != entrant - live_loss + burned_change:
                    raise ValueError('exact value did not reconcile')
                counts['live_down_over_atom'] += int(live_loss>1)
                counts['entrant_live_credit_over_gross'] += int(entrant>deposit)
                counts['entrant_live_credit_over_backing'] += int(entrant>backing)
                peaks['live_value_loss'] = max(peaks['live_value_loss'],live_loss)
                counts['entries'] += 1
                counts['below_100k'] += int(mint<100000)
                counts['pending_fees'] += int(pending>0)
                counts['forfeits'] += int(supply!=live)
                counts['has_leftover'] += int(left!=0)
                counts['low_precision'] += int(parts==1)
                counts['over_backing'] += int(exact>backing)
                counts['old_value_down'] += int(exact>v1-v0)
                counts['old_down_at_least_100k'] += int(exact>v1-v0 and mint>=100000)
                counts['post_value_down'] += int(v1<v0)
                counts['over_gross'] += int(exact>deposit)
                for k,diff in [('old_value_loss',exact-(v1-v0)),('over_backing',exact-backing)]:
                    peaks[k] = max(peaks[k],diff)
    if not counts['entries']:
        raise ValueError('empty comparison')
    return dict(counts, max_target_atoms={k:float(v) for k,v in peaks.items()})


if __name__ == '__main__':
    import sys
    print(json.dumps(entitlement(Path(sys.argv[1]) if len(sys.argv)>1 else
        Path(__file__).resolve().parents[1]/'target/fv',legacy='--legacy' in sys.argv),indent=2))
