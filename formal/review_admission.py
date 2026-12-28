"""Compare the approved mint and cash changes with the frozen pre-change captures.
All values are fixed-mark observations. The final transfer is outside this check.
"""
from collections import Counter
from fractions import Fraction as Q
from math import ceil
import json
from pathlib import Path
import sys

from closeout import scan, differential, fingerprint, digest, trade_errors, price_evidence, boundary_evidence, host_share_evidence
from entry_entitlement import entitlement
from installed_books import check
from observations import entry_values
from settlement_counts import settle, rescue, replay, ONE, NAD


def view_entry(a, result, old, stats):
    side, mark, unit, step, parts, deposit, _, _, _, left, live, supply, bf, qf = a[:14]
    factor = Q(mark, ONE) if side else Q(ONE, mark)
    own_fee, other_fee = (qf,bf) if side else (bf,qf)
    fees = own_fee + other_fee*step*factor/unit
    def value(k):
        x,y,t,h,d,b = a[k:k+6]
        return x*Q(h,t) + (y*Q(h,t)-d*b//NAD)*step*factor/unit
    before, after = value(14),value(20)
    start = before*Q(live,supply) + fees
    m, backing = result[-1],result[1]
    def safe(n):
        per = after/(supply+n) + (fees+left)/(live+n)
        return live*per >= start and n*per <= min(backing, after+left-before)
    if not safe(m):
        raise ValueError('invalid fixed-mark mint')
    # The two constraints are monotone in n. One more whole receipt
    # would be sufficient evidence of any avoidable under-issuance.
    stats['more_feasible'] += int(safe(m+1))
    stats['lower'] += int(m < old)
    stats['higher'] += int(m > old)
    stats['same'] += int(m == old)
    stats['old_above_current_limit'] += int(not safe(old))
    stats['over_one_bp_lower'] += int((old-m)*10000 > old)
    if safe(m+1):
        lo, hi = m+1, max(m+1, old+1)
        while safe(hi):
            hi *= 2
        while hi-lo > 1:
            mid = (lo+hi)//2
            if safe(mid):
                lo = mid
            else:
                hi = mid
        stats['max_feasible_cost_ppb'] = max(stats['max_feasible_cost_ppb'],ceil(Q((lo-m)*10**9,lo)))
        stats['avoidable_over_bp'] += int((lo-m)*10000 > lo)


def residual(a, out, j, book, lane, stats, peaks, marks):
    i = 1-j
    unit, step = a[5+i], a[5+j]
    own, total, shares = book[13*i+5:13*i+8]
    reserve = book[13*j+5]
    debt = book[13*i+9]
    index = book[13*j+10]
    price,decimals,prefix,base,quote = map(int,marks[:5])
    status = marks[5+i]
    if (base,quote)[i] != debt:
        raise ValueError('borrowed leg differs from principal')
    allowance = min(2**64-1, ceil(Q(reserve,total))+ceil(Q(index,NAD)))
    gap = debt-reserve*shares//total
    normalized = abs(reserve*step*shares//total - debt*step)
    pending = normalized > ceil(Q(reserve*step,total))+step
    stats['pending_total'] += int(pending)
    direction = 'debt' if gap>0 else 'claim'
    post = Q(reserve*shares,total)
    local = Q(a[j]*shares,a[4]*step)
    planned = Q(out[8+j]*shares,total)
    # Local obligation, issuance at a changed reserve/share ratio, then
    # the final reserve correction. Never infer a loss from the sign alone.
    local_gap = debt-local
    basis_change = Q(shares*(a[j]*total-out[8+j]*a[4]*step),a[4]*step*total)
    book_change = Q(shares*(out[8+j]-reserve),total)
    if debt-post != local_gap + basis_change + book_change:
        raise ValueError('decomposition')
    if not price:
        raise ValueError('missing installed price')
    price = Q(price,ONE) if i else Q(ONE,price)
    borrowed = step*price
    target = own*shares//total * unit
    opposite = int(int(post)*borrowed)
    owed = int(debt*borrowed)
    exposure = abs(opposite-owed)
    nav = target + opposite - owed
    ideal = exposure + (exposure*opposite//target if target else 0)
    value_limit = int(allowance*borrowed) + max(int(borrowed),unit) + 1
    if abs(gap)<=allowance:
        # Recompute this branch as well. Separately floored values can add
        # one unit, even when the unconverted amounts are within one step.
        if exposure > value_limit or status != 'Settled':
            raise ValueError(('inside raw allowance', status, exposure, value_limit))
        stats['inside_but_pending'] += int(pending)
        stats['inside_controller_'+status] += 1
        return pending
    def add(name, condition=True):
        stats[direction+'_'+name] += int(condition)
    add('outside')
    add(lane)
    add('controller_'+status)
    if status!='Settled':
        add(status+'_crossed_on_install',abs(debt-int(planned))<=allowance)
        add(status+'_above_one_pct',exposure*100 > nav)
        add(status+'_above_one_bp',exposure*10000 > nav)
    dust_limit = min(10**(decimals-5), max(0,nav)//1_000_000)
    suppressed = ideal <= dust_limit or exposure<=value_limit
    add('dust_only',suppressed and exposure>value_limit)
    if suppressed != (status=='Settled') or status=='err':
        raise ValueError(('disposition',status,exposure,value_limit,ideal,dust_limit))
    add('local_same_direction',(debt-int(local) if gap>0 else int(local)-debt)>allowance)
    add('sign_reversal',(int(local)-debt if gap>0 else debt-int(local))>allowance)
    add('after_issuance',abs(debt-int(local))<=allowance and abs(debt-int(planned))>allowance)
    add('on_install',abs(debt-int(planned))<=allowance)
    add('pending',pending)
    add('within_value_rounding',exposure<=value_limit)
    add('relative_dust_possible',ideal <= max(0,nav)//1_000_000 and exposure>value_limit)
    add('beyond_both',exposure>value_limit and ideal>max(0,nav)//1_000_000)
    add('negative_nav',nav<0)
    add('no_equity',nav==0)
    add('over_bp',exposure*10000 > nav)
    if nav>0:
        ratio = Q(exposure,nav)
        if direction not in peaks or ratio>peaks[direction][0]:
            peaks[direction] = (ratio,dict(claim=int(post),debt=debt,allowance=allowance,
                local_claim=int(local),exposure_pct=round(float(100*ratio),6),lane=lane,
                nav_in_target_atoms=str(Q(nav,unit)),value_rounding=exposure<=value_limit,status=status))
    return pending


def compare(current, previous):
    files = sorted(f.relative_to(current) for f in current.glob('seed[1-4]/*.txt'))
    if len(files)!=132 or files!=sorted(f.relative_to(previous) for f in previous.glob('seed[1-4]/*.txt')):
        raise ValueError('different file sets')
    cash, gaps, entries = Counter(),Counter(),Counter()
    peaks = {}
    for file in files:
        p,q = current/file, previous/file
        if file.stem not in ('hlp','terminal','rescue','positions'):
            if p.read_bytes()!=q.read_bytes():
                raise ValueError(('unexpected changes',file))
            continue
        def records(f):
            result = {}
            with f.with_name(f.stem+'-installed.tsv').open() as stream:
                for row in stream:
                    k,*v = map(int,row.split())
                    if k in result or len(v)!=26:
                        raise ValueError('invalid snapshot')
                    result[k]=v
            return result
        fresh, original = records(p), records(q)
        marks={}
        with p.with_name(p.stem+'-marks.tsv').open() as stream:
            for row in stream:
                k,*fields=row.split()
                if int(k) in marks or len(fields)!=7:
                    raise ValueError('bad marks')
                marks[int(k)]=fields
        with p.open() as x, q.open() as y:
            for k,(s,t) in enumerate(zip(x,y,strict=True),1):
                if s.startswith('entry_v2 '):
                    now,old = [list(map(int,u.split(' = ')[0].split()[1:])) for u in (s,t)]
                    if not t.startswith('entry_v2 ') or now[:20] != old[:20]:
                        raise ValueError(('changed entry inputs',file,k))
                    view_entry(now,list(map(int,s.split(' = ')[1].split())),int(t.split()[-1]),entries)
                elif s!=t:
                    raise ValueError(('unrelated change',file,k))
                if k not in fresh:
                    continue
                recent, prior = fresh.pop(k), original.pop(k)
                pre, result = s.split(' = ')
                family,*args = pre.split()
                a,out = list(map(int,args)),list(map(int,result.split()))
                if family=='rescue_settled_v2':
                    a,out=rescue(a,out)
                expected = prior.copy()
                mark=marks.pop(k)
                pending = False
                cash['plans']+=1
                for i in range(2):
                    if a[14] & (1<<i) or not a[2+i]:
                        continue
                    j=1-i
                    ratio=Q(a[9],ONE) if i else Q(ONE,a[9])
                    _,lane,due=settle(a[i],a[j],a[2+i],a[4],a[5+i],a[5+j],a[7+j],ratio,*a[10+2*i:12+2*i])
                    pending |= residual(a,out,j,recent,lane,gaps,peaks,mark)
                    if mark[5+i] != 'Settled':
                        gaps[mark[5+i]+'_'+file.stem+'_'+family] += 1
                    if due:
                        z=13*i
                        paid=min(due,prior[z+12])
                        cash['positive']+=1
                        cash['partial']+=int(paid<due)
                        for col,sign in [(0,-1),(5,-1),(11,1),(12,-1)]:
                            expected[z+col]+=sign*paid
                if int(mark[2]) != int(pending):
                    raise ValueError(('prefix discrepancy',file,k))
                if expected!=recent:
                    raise ValueError(('unexplained ledger delta',file,k))
        if fresh or original or marks:
            raise ValueError('unpaired ledgers')
    return dict(payments=cash, residual=gaps, comparisons=entries,
                largest_relative_exposure={k:v[1] for k,v in peaks.items()})


def validation(work, old):
    # Entries can change their outputs and the resulting reserve fields.
    # Retain the previous reference for every other comparison.
    reference = json.loads(Path(__file__).with_name('closeout-baseline.json').read_bytes())
    counts, panics, files, inventory = scan(work)
    by_group, refused = differential(work, counts)
    totals = sum(by_group.values(), Counter())
    caught = {k:fingerprint(v) for k,v in panics.items()}
    if refused or caught != reference['panics'] or trade_errors(work)!=reference['trade_errors']:
        raise ValueError('refusal or helper panic fingerprints changed')
    if price_evidence(work) != json.loads((work/'price-evidence.json').read_bytes()):
        raise ValueError('price controls changed')
    boundary_evidence(work)
    host_share_evidence(work)
    old_files = {name:digest((old/name).read_bytes()) for name in files}
    base = digest(json.dumps(old_files,sort_keys=True).encode())
    if base != reference['corpus_sha256']:
        raise ValueError('the prior corpus is not the frozen reference')
    changed = sorted(k for k in files if files[k]!=old_files[k])
    if changed != [f'seed{i}/hlp.txt' for i in range(1,5)]:
        raise ValueError('unexpected change to recorded files')
    snapshots = {str(file.relative_to(work)):digest(file.read_bytes())
                 for file in work.glob('seed[1-4]/*.tsv')}
    return dict(totals=totals,rows=sum(counts.values()),families=len(inventory),panics=caught,
                original=base,changed=changed,corpus=digest(json.dumps(files,sort_keys=True).encode()),
                sidecars=digest(json.dumps(snapshots,sort_keys=True).encode()))


if __name__=='__main__':
    work,old=map(Path,sys.argv[1:])
    report=compare(work,old)
    report.update(entries=entitlement(work),book=check(work),nav=entry_values(work),plan=replay(work),
                  validation=validation(work,old))
    print(json.dumps(report,sort_keys=True,indent=2))
