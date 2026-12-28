"""Replay recorded rebuilds using rational values before each specified rounding.
Keep foregone principal separate from the residual of whole-atom rounding.
"""
from collections import Counter
from fractions import Fraction
from math import ceil
from pathlib import Path
import json

NAD = 10**9
ONE = 10**18


def settle(own, other, equity, supply, unit, step, index, price, live, principal):
    """Return the installed shares, debt shares, debt, claim and branch."""
    if not equity:
        return (0, 0, 0, 0), 'empty', 0
    if not (supply and own and index and unit and step and live <= principal):
        raise ValueError('invalid settlement inputs')

    def affordable(n):
        # Largest scaled debt-shares whose floored token debt fits the claim.
        reserve = n * other // (supply * step)
        shares = ceil(Fraction((reserve+1)*NAD, index)) - 1
        return (shares, shares * index // NAD)

    def value(debt):
        return equity + int(debt*step*price)

    shares, debt = affordable(supply * equity // own)
    outside = own + ceil(other*price)
    issued = supply * value(debt) // outside
    rest = value(debt) - ceil(Fraction(issued*outside, supply))
    lane = 'ordinary'
    if issued * other < debt * step * supply:
        lower, payment = affordable(issued)
        if payment < debt:
            delta = value(debt)-value(payment)
            if delta <= rest:
                shares, debt, rest = lower, payment, rest-delta
                lane = 'rest_funds_change'
            elif 2*rest > equity:
                issued, shares, debt, rest = 0, 0, 0, equity
                lane = 'unfunded_above_half'
            else:
                lane = 'unfunded_at_or_below_half'
    if 2*rest > equity:
        issued, shares, debt, rest = 0, 0, 0, equity
    gross = rest // unit
    credit = gross if live == principal else gross*live//principal
    forfeited = gross-credit
    if live != principal and forfeited != ceil(Fraction(gross*(principal-live),principal)):
        raise ValueError('forfeiture does not reconcile')
    dust = value(debt)*supply - issued*outside - (credit+forfeited)*unit*supply
    if not 0 <= dust < supply*(unit+1):
        raise ValueError('unexplained settlement remainder')
    return (issued, shares, debt, credit), lane, forfeited


def debt_gaps(a, out, counts, family):
    """Use the plan's integer reserves and post-mint supply. An installed
    reserve can differ, so these are plan checks only."""
    supply = a[4] + sum(out[i] for i in (0,1) if not a[14] & (1<<i))
    for i in (0,1):
        if a[14] & (1<<i) or not a[2+i]:
            continue
        other = 1-i
        reserve, index = out[8+other], a[7+other]
        owed = out[3+2*i]
        claim = reserve*out[i]//supply
        allowance = min(2**64-1, ceil(Fraction(reserve, supply)) + ceil(Fraction(index,NAD)))
        # The builder measures against ordinary ownership before both vaults
        # are added. This differs from the final pro-rata claim.
        local = a[other]*out[i]//(a[4]*a[5+other])
        counts['gap_checks'] += 1
        counts['already_short_locally'] += int(owed-local > allowance)
        if owed-claim > allowance:
            counts[family+'_short'] += 1
            counts['short_after_only'] += int(owed-local <= allowance)
            counts['short_with_both_issued'] += int(bool(out[0] and out[1]))
        if claim-owed > allowance:
            counts['long_after_only'] += int(local-owed <= allowance)
        counts['claim_exceeds_debt'] += int(claim > owed)
        counts['debt_exceeds_claim'] += int(owed > claim)
        counts['claim_above_allowance'] += int(claim-owed > allowance)
        counts['debt_above_allowance'] += int(owed-claim > allowance)
        if abs(claim-owed) > allowance:
            counts['over_with_frozen_peer'] += int(a[14] != 0)
            counts['over_with_both_issued'] += int(bool(out[0] and out[1]))


def reserves(a, family, out):
    # Old funded legs can differ from indexed debt. A frozen vault keeps
    # its leg and pays no new interest. Both equations are in token atoms.
    for i in (0, 1):
        other = 1-i
        h = 15+4*other
        frozen = a[14] & (1 << other)
        if family == 'rebuilt':
            interest = 0 if frozen else max(a[h+1]*a[7+i]//NAD - a[h+2], 0)
            own = a[23+i] - a[25+i] - interest
        else:
            own = a[23+i]//a[5+i] + a[2+i]//a[5+i]
        funded = a[h+3] if frozen else out[3+2*other]
        if own - out[6+i] + funded != out[8+i]:
            raise ValueError(('planned reserve',family,i))


def rescue(a, out):
    """Reconstruct from the second snapshot and the agreed rescue amounts.
    Initial flash pricing and the first frozen-curve point are not derived here.
    """
    if len(a) != 38 or len(out) != 25 or a[18] not in (0,1):
        raise ValueError('rescue schema changed')
    target = 1-a[18]
    units = a[8:10] if target == 0 else a[8:10][::-1]
    inventory, supply, indexes, mark = a[19:21], a[21], a[22:24], a[24]
    if not supply or not mark or not all(units):
        raise ValueError('invalid rescue snapshot')
    frozen = a[25] & ~(1 << target)
    vault = [a[26:32], a[32:38]]
    active = [0 if frozen & (1<<i) else v[0] for i,v in enumerate(vault)]
    equity = []
    funded = [0,0]
    fixed = [0,0]
    for i,v in enumerate(vault):
        other = 1-i
        price = Fraction(mark,ONE) if i else Fraction(ONE,mark)
        if frozen & (1<<i):
            fixed[other] = v[3]*units[other]
        else:
            funded[other] = v[1]*indexes[other]//NAD*units[other]
        net = inventory[other]*active[i]//supply - funded[other]
        equity.append(inventory[i]*active[i]//supply + int(net*price))
    book = [inventory[i]-equity[i]-funded[i]-fixed[i] for i in (0,1)]
    removed, paid = out[0]*units[target], out[3]*units[1-target]
    book[target] += equity[target]-out[6]-removed
    book[1-target] += paid
    equity[target] = out[6]
    own = [book[i]+fixed[i] for i in (0,1)]
    if min(book+equity) < 0 or out[7:15] != [removed,paid,*equity,*book,*own]:
        raise ValueError('rescue ownership')
    return [*own, *equity, supply-sum(active), *units, *indexes, mark,
            *vault[0][4:], *vault[1][4:], frozen, *vault[0][:4], *vault[1][:4], *book], out[15:]


EXPECTED = {
    'settled': 11616, 'rebuilt': 30843, 'rescue_settled_v2': 501, 'empty': 32106, 'frozen': 9939,
    'ordinary': 30538, 'rest_funds_change': 11410, 'unfunded_above_half': 12,
    'unfunded_at_or_below_half': 1915, 'partly_forfeited': 410,
    'retained_positive': 204, 'retained_over_one': 108,
    'gap_checks': 43875, 'claim_exceeds_debt': 10972, 'debt_exceeds_claim': 3123,
    'claim_above_allowance': 3694, 'debt_above_allowance': 24,
    'already_short_locally': 42, 'long_after_only': 3694, 'short_after_only': 5,
    'over_with_frozen_peer': 0, 'over_with_both_issued': 3699, 'short_with_both_issued': 5,
    'rebuilt_short': 19, 'settled_short': 5,
}


# The newer entry rule changes later replay inputs. Keep the historical
# reference separate and pin every count, including unchanged discrepancies.
V12_EXPECTED = dict(EXPECTED, settled=11641, ordinary=30551, empty=32126,
                    gap_checks=43887, claim_exceeds_debt=10993, debt_exceeds_claim=3136,
                    rest_funds_change=11413, frozen=9957, unfunded_at_or_below_half=1911)


def coverage(counts, *, v12=False):
    # Pin observed discrepancies for review. This is a regression guard on
    # evidence. The nonzero excesses remain open verification obligations.
    if dict(counts) != (V12_EXPECTED if v12 else EXPECTED):
        raise ValueError(f'settlement branch coverage changed: {dict(counts)}')
    return dict(counts)


def replay(work, *, v12=False):
    counts = Counter()
    for seed,source in ((i,f) for i in range(1,5) for f in ('hlp','positions','terminal','rescue')):
        with (work / f'seed{seed}/{source}.txt').open() as stream:
            for number, row in enumerate(stream,1):
                if not row.startswith(('settled ', 'rebuilt ', 'rescue_settled_v2 ')):
                    continue
                pre, result = row.split(' = ')
                family, *fields = pre.split()
                if result.strip() == 'err':
                    counts['refused'] += 1
                    continue
                a = list(map(int,fields))
                out = list(map(int,result.split()))
                if family == 'rescue_settled_v2':
                    a,out = rescue(a,out)
                if len(out) != 10 or len(a) != {'settled':25,'rebuilt':27,'rescue_settled_v2':25}[family]:
                    raise ValueError('settlement schema changed')
                counts[family] += 1
                for i in (0,1):
                    other = 1-i
                    if a[14] & (1<<i):
                        counts['frozen'] += 1
                        start = 15+4*i
                        held, debt = a[start:start+2]
                        expected = (held,debt,debt*a[7+other]//NAD,0)
                    else:
                        price = Fraction(a[9],ONE) if i else Fraction(ONE,a[9])
                        live, principal = a[10+2*i:12+2*i]
                        expected, lane, omitted = settle(a[i], a[other], a[2+i], a[4], a[5+i], a[5+other],
                            a[7+other], price, live, principal)
                        counts[lane] += 1
                        counts['partly_forfeited'] += int(live<principal)
                        counts['retained_positive'] += int(omitted>0)
                        counts['retained_over_one'] += int(omitted>1)
                    got = out[i],out[2+2*i],out[3+2*i],out[6+i]
                    if got != expected:
                        raise ValueError((seed,number,family,i,expected,got))
                reserves(a,family,out)
                debt_gaps(a,out,counts,family)
    return coverage(counts, v12=v12)


if __name__ == '__main__':
    work = Path(__file__).resolve().parents[1] / 'target/fv'
    print(json.dumps(replay(work),indent=2,sort_keys=True))
