"""Verify pre-existing settlement refusals against signed accounting identities.
The branch predicates use primitive amounts and observed intermediate snapshots.
Returned error names and outputs are checked only after predicting each refusal.
This is a diagnostic replay, not an independent full transition model.
"""
from collections import Counter
import csv
import hashlib
import json
import re

from observe import BASE, WORK, select

if not __debug__:
    raise SystemExit("This verifier requires Python assertions.")

SCALE = 10**18


def rows(blob, tag):
    return [list(map(int, x.split())) for x in re.findall(rf'^FV {tag} ([0-9 -]+)$', blob, re.M)]


def last(blob, tag):
    return rows(blob, tag)[-1]


def trunc(a, b):
    assert b > 0
    return (1 if a >= 0 else -1) * (abs(a) // b)


def ordinary(data):
    x, y, s, b, q, db, dq, got_x, got_y = data
    assert x > 0 and y > 0 and s > 0 and b+q <= s
    # The borrowed claims are the opposite reserve share of each vault.
    bx, by, qx, qy = x*b//s, y*b//s, x*q//s, y*q//s
    e = bx + trunc((by-db)*x, y)
    f = qy + trunc((qx-dq)*y, x)
    ox, oy = x-e-dq, y-f-db
    assert (ox, oy) == (got_x, got_y)
    return ox, oy, e, f, bx, by, qx, qy


def adjusted(data, frozen):
    a, b, e, f, *_ = ordinary(data)
    m, offx, offy, lb, lq, dx, dy, got_x, got_y = frozen
    x = offx + (e if m & 1 else 0) + (data[6]-lq if m & 2 else 0)
    y = offy + (f if m & 2 else 0) + (data[5]-lb if m & 1 else 0)
    assert (dx,dy,got_x,got_y) == (x,y,a+x,b+y)
    return a+x, b+y


def checked_endpoint(t):
    mode, valid, paid, other, x, y, u, v, inv_x, inv_y, mark, end, mask, shares, collateral, deficit, center, px, py = t
    assert (valid,paid,other,deficit,center) == (1,1,1,1,1)
    assert shares == collateral == 0 and mark == end > 0
    assert 0 < u <= min(x,inv_x) and 0 < v <= min(y,inv_y)
    assert (u,v) == (inv_x+px,inv_y+py)
    # Re-evaluate the price-ray intersection, including the unchanged branch.
    expected = (x,y)
    if x > inv_x or y > inv_y:
        expected = (inv_x,y*inv_x//x) if y*inv_x//x <= inv_y else (x*inv_y//y,inv_y)
    assert (u,v) == expected and abs(x*v-y*u) <= max(x,y)
    return (mode,mask,'exact point' if (x,y)==(u,v) else 'floor intersection')


def classify_curve(blob, raw, args):
    for vector in rows(blob,'BASIS'):
        ordinary(vector)
    data = last(blob,'BASIS')
    x,y = data[:2]
    a,b,e,f,bx,by,qx,qy = ordinary(data)
    mask = 0
    if rows(blob,'TRADE'):
        ema, valid, wiped, mask, off_x, off_y, token_in, sale, token_out, initialized = last(blob,'TRADE')
        assert valid and initialized and not wiped and token_in != token_out
        assert args[0] == 5 and args[2] == 1 and args[5] > args[6] and args[36] == sale
        principal, interest, protocol, start_x, start_y = last(blob,'APPLY')
        assert principal + interest == args[5]-args[6] and protocol <= interest
        if ema:
            old_x,old_y = last(blob,'START')
            assert (old_x + off_x, old_y + off_y) == (start_x,start_y)
        path = 'EMA inventory' if ema else 'curve sale'
    else:
        valid,wiped,mask,asset,full,debt = last(blob,'RECOVERY')
        assert valid and not wiped and full and args[9] < debt
        path = 'external recovery'
        ema = False
    expected = 'InsufficientLiquidity'
    if min(a,b) <= 0:
        margin = min(a,b)
        category = 'ordinary inventory'
        # Even adding frozen adjustments from the same loss interval cannot
        # restore these cases. Recalculate with the current claims.
        if mask:
            m,fx,fy,lb,lq,*_ = last(blob,'FROZEN')
            assert m == mask
            assert min(a+fx+(e if m&1 else 0)+(data[6]-lq if m&2 else 0),
                       b+fy+(f if m&2 else 0)+(data[5]-lb if m&1 else 0)) <= 0
        axis = 'base' if a<=0 else 'quote'
        assert 'FV KEEP ' in blob
    elif mask:
        a,b = adjusted(data,last(blob,'FROZEN'))
        assert min(a,b) <= 0 and 'FV KEEP ' in blob
        margin = min(a,b)
        category = 'frozen inventory'
        axis = 'base' if a<=0 else 'quote'
    elif 'FV LOSS' not in blob:
        assert ema and 'FV START_MARK' in blob and 'FV KEEP' not in blob
        _,ix,iy,dx,dy = last(blob,'SHIFT')
        assert (a,b,off_x,off_y)==(ix,iy,dx,dy)
        assert ix+dx > 0 and iy+dy < 0 and 0 < start_x <= ix and 0 < start_y <= iy
        margin = iy+dy
        expected,category,axis = 'BrokenInvariant','stale offset','quote'
    else:
        assert 'FV REHEDGE' in blob
        m,mark,debt_y,debt_x,eq_x,eq_y,got_bx,got_qy = last(blob,'EQUITY')
        assert m == 0 and mark > 0 and (bx,qy)==(got_bx,got_qy)
        ex = bx + trunc((by-debt_y)*SCALE,mark)
        ey = qy + trunc((qx-debt_x)*mark,SCALE)
        assert (ex,ey)==(eq_x,eq_y)
        if min(ex,ey) < 0:
            margin = min(ex,ey)
            category,expected = 'negative active equity','HlpSettlementUnavailable'
            axis = 'base' if ex<0 else 'quote'
        else:
            vx,vy,dx,dy = last(blob,'BOOK')
            final_x,final_y = x-ex-debt_x,y-ey-debt_y
            assert (vx+dx,vy+dy)==(final_x,final_y) and min(final_x,final_y)<0
            margin = min(final_x,final_y)
            category,axis = 'negative ordinary book','base' if final_x<0 else 'quote'
    variants = re.findall(r'FV ALTBEGIN (\d+)\n(.*?)FV ALTEND',raw,re.S)
    assert [int(key) for key, _ in variants] == ([2,3] if ema else [])
    endpoint = ''
    for key,trial in variants:
        mode = int(key)
        success = rows(trial,'ALTOK')
        if success:
            assert len(success) == 1 and len(rows(trial, 'PROBES')) == 1
            assert success[0][4:6] == [start_x,start_y]
            pairs,lost,gained,missing,cache,reverse = last(trial,'PROBES')
            assert pairs > 0 and lost == gained == 0 and pairs + missing == 8 and reverse == 1
            assert cache == int(success[0][4:6] == success[0][6:8])
        if category == 'stale offset' and mode == 2:
            assert checked_endpoint(success[0]) == (2,0,'exact point')
            endpoint='pre-settlement mark, exact point'
        elif category == 'negative active equity' and mode == 3:
            typ,new_mask,kind = checked_endpoint(success[0])
            assert typ == 3 and new_mask == (1 if axis=='base' else 2)
            endpoint='existing freeze, '+kind
        else:
            assert not success and f'FV ALTERROR {mode} ' in trial and f'error_name: "{expected}"' in trial
    return category,axis,expected,path,endpoint,margin


def check_cash(blob, args):
    u,v,price,debt,principal,claim,credit,held_t,held_b,cash,live,total,_ = args
    valid,wiped,mask,asset,exact,recorded,begun = last(blob,'FLASH')
    dt,db,pt,pb,share,supply,collateral,receipts = last(blob,'PRINCIPAL')
    assert valid and wiped and begun and credit == recorded and receipts == live
    assert min(u,v,price,total,supply)>0 and 0<live<=total and 0<share<=supply
    assert (pt*share//supply,pb*share//supply)==(collateral,claim)
    assert dt > 0 and db==0 and pt>0 and pb>0 and collateral>0
    # The exact quoted amount is replayed even when the recorder perturbed credit.
    assert claim>debt+cash and principal==debt
    assert len(rows(blob,'CASH'))==4 and len(rows(blob,'ALTCASH'))==2
    for payment,got in zip([credit,exact,exact,credit],rows(blob,'CASH')):
        assert got==[cash+payment,claim+payment-debt,claim,debt,0,0,0]
        assert got[1]-got[0]==claim-debt-cash>0
    for payment,got in zip([exact,credit],rows(blob,'ALTCASH')):
        surplus=claim+payment-debt
        holders=surplus*live//total
        forfeited=min(surplus-holders,cash+payment)
        assert got[:6]==[payment,surplus,holders,0,forfeited,cash+payment-forfeited]
        assert got[6:]==[1]*14 and holders+forfeited<=surplus
    assert re.search(r'FV ORIGINAL .*error_name: "InsufficientLiquidity"',blob)
    return ('cash vs surplus','borrowed','InsufficientLiquidity',
            'quoted' if exact==credit else 'varied and quoted','zero loss, cash and ledger checks passed',cash + debt - claim)


def check_terminal_population(cases):
    """A separate diagnostic over every recorded success and refusal."""
    predicted = set()
    count = 0
    for seed in range(1,5):
        with (BASE / f'seed{seed}/terminal.txt').open() as stream:
            for n, line in enumerate(stream,1):
                if not line.startswith('terminal_flash '):
                    continue
                inputs, outputs = line.strip().split(' = ')
                args = list(map(int,inputs.split()[1:]))
                assert len(args) == 13 and min(args) >= 0
                debt,claim,cash = args[3],args[5],args[9]
                refused = claim > cash + debt
                if refused:
                    predicted.add((seed,'terminal',n))
                assert (outputs == 'err') == refused
                if not refused:
                    assert len(list(map(int, outputs.split()))) == 7
                count += 1
    assert count == 3072
    assert predicted == {k for k,call in cases.items() if call.startswith('terminal_flash ')}
    assert len(predicted) == 9
    return dict(total=count, accepted=count-len(predicted), refused=len(predicted))


def schedule(trace, suite, n, args, path):
    if path == 'external recovery':
        assert args[9] == 0
        assert re.search(rf'^FV SCHEDULE_ERR {suite} {n} .*error_name: "PositionNotLiquidatable"', trace, re.M)
        return 'full quote refused, PositionNotLiquidatable'
    if path == 'curve sale':
        (numbers,) = rows(trace, f'SCHEDULE {suite} {n}')
        take,sold,payment,recorded,obligation,burned,shares,slot,risk_slot = numbers
        assert slot == risk_slot and take == sold and shares == burned == args[3]
        assert payment == obligation < recorded == args[6] == args[36]
        (trial,) = re.findall(r'FV STANDARD_BEGIN\n(.*?)FV STANDARD_END .*?error_name: "InsufficientLiquidity"',trace,re.S)
        principal,interest,protocol,x,y = last(trial,'APPLY')
        assert principal + interest == args[5]-payment and protocol <= interest
        assert last(trial,'KEEP') == [x,y]
        a,b,*_ = ordinary(last(trial,'BASIS'))
        assert a > 0 and b < 0
        return f'quoted repayment {payment} also rejected, negative quote inventory'
    if path == 'EMA inventory':
        return 'emergency quote prepared'
    return 'replayed original terminal quote'


ASSESSMENT = {
    'stale offset': 'confirmed helper sequencing defect',
    'negative active equity': 'likely freeze timing gap',
    'cash vs surplus': 'synthetic wipe, restrictive cash guard',
    'negative ordinary book': 'guard justified, book infeasible',
    'frozen inventory': 'guard justified, frozen inventory infeasible',
    'ordinary inventory': 'guard justified, inventory infeasible',
}


def reconcile():
    cases=select()
    population=check_terminal_population(cases)
    results=[]
    for seed in range(1,5):
        folder=WORK/f'seed{seed}'
        for suite in ('positions','terminal'):
            assert (folder/f'{suite}.txt').read_bytes()==(BASE/f'seed{seed}/{suite}.txt').read_bytes()
        trace=(folder/'trace.log').read_text(encoding='utf-8')
        for suite,n,raw in re.findall(r'FV BEGIN (\w+):(\d+)\n(.*?)FV END',trace,re.S):
            call=cases.pop((seed,suite,int(n)))
            name,*fields=call.split(' = ')[0].split()
            args=list(map(int,fields))
            # Never use experimental outcomes as inputs to baseline accounting.
            blob=re.sub(r'FV ALTBEGIN .*?FV ALTEND\n','',raw,flags=re.S)
            if name=='terminal_flash':
                details=check_cash(blob,args)
            else:
                details=classify_curve(blob,raw,args)
            category,axis,expected,path,endpoint,margin=details
            assert margin < 0
            actual=re.search(r'FV RESULT .*?error_name: "(\w+)"',blob)[1]
            assert expected==actual
            admission=schedule(trace,suite,n,args,path)
            results.append(dict(seed=seed,file=suite+'.txt',line=n,family=name,
                sha256=hashlib.sha256(call.encode()).hexdigest(),path=path,error=actual,
                cause=category,axis=axis,margin=margin,units='atoms' if name=='terminal_flash' else 'nad',
                assessment=ASSESSMENT[category] if path!='external recovery' else 'fixture outside full quote eligibility',
                admission=admission,comparison=endpoint or 'no admissible point or book established'))
    assert not cases and len(results)==19
    counts=Counter(row['cause'] for row in results)
    assert counts == {'cash vs surplus':9, 'ordinary inventory':4, 'frozen inventory':1,
                      'negative ordinary book':2, 'negative active equity':2, 'stale offset':1}
    with (WORK/'cases.csv').open('w',newline='',encoding='utf-8') as f:
        writer=csv.DictWriter(f,fieldnames=list(results[0]))
        writer.writeheader()
        writer.writerows(results)
    summary = json.dumps(dict(refusals=counts, terminal_population=population),indent=2)
    (WORK/'summary.json').write_text(summary+'\n',encoding='utf-8')
    print(summary)


if __name__=='__main__':
    reconcile()
