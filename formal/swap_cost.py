"""Match the S-3 cost of each recorded spot settlement with the same swap's fee credit.

All comparisons use rational numbers. Prices are target units per borrowed unit
for the settlement and input units per target unit for reimbursement.
"""
from collections import Counter
from fractions import Fraction as Q
from hashlib import sha256
from math import ceil
from pathlib import Path
import json
import sys

from settlement_counts import settle, ONE

Q64 = 1 << 64


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def rate(base_price, source, dest):
    if source == dest:
        return Q(1)
    return Q(base_price, ONE) if source == 0 else Q(ONE, base_price)


def loss_at_end(a, out, i):
    j = 1-i
    s, u, v = a[4], a[5+i], a[5+j]
    price = rate(a[9], j, i)
    h, debt = out[i], out[3+2*i]
    expected, _, forfeit = settle(a[i], a[j], a[2+i], s, u, v, a[7+j], price, *a[10+2*i:12+2*i])
    check(expected == (h, out[2+2*i], debt, out[6+i]), "settlement output")
    gross = (out[6+i]+forfeit)*u
    exact_outside = a[i] + a[j]*price
    exact_debt = debt*v*price
    loss = a[2+i] + exact_debt - Q(h,s)*exact_outside - gross
    dust = a[2+i] + int(exact_debt) - Q(h,s)*ceil(exact_outside) - gross
    cap = u + 1 + Q(h,s)
    check(0 <= dust < u and dust <= loss < cap, "end-mark rounding bound")
    return loss, cap


def vault_credit(fields, eligible, charge):
    # Index growth times receipt count plus the second distribution carry.
    # A slot boundary can move the old waiting balance into holder indexes.
    _, live, w, nw, g, c, r, cp, ng, nc, nr, ncp, old, new, nlive = fields
    check(live == nlive and cp <= old <= new == ncp, "fee index snapshot")
    gain = (nw-w)*Q64 + (ng-g)*live + (nc-c) + (nr-r)
    check(gain == charge*Q64 + eligible*(new-cp), "fee publication or carry")
    # Exclude any entitlement between the previous checkpoint and this swap.
    return Q(gain - eligible*(old-cp), Q64)


def observe(folder, reference):
    for seed in range(1, 5):
        source = folder / f"seed{seed}"
        for name in ("hlp.txt", "hlp-installed.tsv", "hlp-marks.tsv"):
            data = (source / name).read_bytes()
            check(data and sha256(data).digest() ==
                  sha256((reference/source.name/name).read_bytes()).digest(), ("capture changed", seed, name))
        lines = (source/"hlp.txt").read_text().splitlines()
        marks = {int(f[0]): f[1:] for f in (r.split() for r in (source/"hlp-marks.tsv").read_text().splitlines())}
        installed = {int(f[0]): f[1:] for f in (r.split() for r in (source/"hlp-installed.tsv").read_text().splitlines())}
        expected = {n for n, row in enumerate(lines, 1) if row.startswith("settled ") and not row.endswith(" = err")}
        stream = iter((source/"s3.tsv").read_text().splitlines())
        for header in stream:
            f = list(map(int, header.split()))
            n, side, gross, net, start, _, _, bps, junior, supply, *rest = f
            check(len(f) == 17 and n in expected and side in (0, 1), ("unexpected observation", seed, n))
            expected.remove(n)
            left, right = lines[n-1].split(" = ")
            a = list(map(int, left.split()[1:]))
            out = list(map(int, right.split()))
            check(len(a) == 25 and len(out) == 10 and gross-net == sum(f[12:14]), "swap input")
            vaults = [list(map(int, next(stream).split())) for _ in range(2)]
            owed = [0, 0]
            for i, fields in enumerate(vaults):
                check(fields[:2] == [i, a[10+2*i]] and f[14+i] == a[15+4*i], "vault identity")
                if not fields[1] or not f[14+i] or f[16] & (1<<i):
                    continue
                conversion = rate(start, i, side)
                if side != i:
                    conversion = max(conversion, Q(f[5+i], ONE))
                owed[i] = ceil((a[5+i]+3)*conversion/a[5+side])
            fee = ceil(Q(max(0, gross-sum(owed))*bps, 10000))
            senior = fee*(10000-junior)//10000
            for i, fields in enumerate(vaults):
                credit = senior*f[10+i]//max(1, supply)
                charge = f[12+i]
                check(charge == max(0, owed[i]-credit), ("up-front charge", seed, n, i))
                received = vault_credit(fields, f[10+i], charge)
                if a[14] & (1 << i) or not a[2+i]:
                    yield None
                    continue
                check(owed[i] > 0, "active settlement had no starting budget")
                loss, cap = loss_at_end(a, out, i)
                convert = rate(a[9], i, side)/a[5+side]
                check(int(marks[n][1]) == 12, "market precision")
                matches_leg = tuple(map(int, installed[n][13*i+7:13*i+9])) == (out[i], out[2+2*i])
                yield (i != side, loss*convert, cap*convert, received, owed[i],
                       (a[5+i]+3)*convert, a[5+side], loss/a[5+i], gross,
                       int(marks[n][0]) == a[9], matches_leg)
        check(not expected, ("missing observations", seed, len(expected)))


def review(folder, reference):
    counts, maxima = Counter(), Counter()
    for record in observe(folder, reference):
        counts["legs"] += 1
        if not record:
            counts["frozen_or_empty"] += 1
            continue
        cross, cost, cap, received, budget, full, unit, target, gross, mark_ok, leg_ok = record
        key = "cross" if cross else "same"
        counts[key] += 1
        gap = max(Q(0), cost-received)
        counts[key+"_uncovered"] += gap > 0
        counts["installed_mark_changed"] += not mark_ok
        counts["installed_leg_changed"] += not leg_ok
        counts["uncovered_mark_changed"] += bool(gap) and not mark_ok
        counts["uncovered_leg_changed"] += bool(gap) and not leg_ok
        counts[key+"_above_full_allowance"] += cost > full
        check(ceil(gap) <= max(0, ceil(cap-received)), "gap bound")
        check((cost <= received + ceil(gap)) and (not gap or cost > received + ceil(gap)-1), "gap rounding")
        counts[key+"_full_allowance_above_budget"] += full > budget
        counts[key+"_actual_cost_above_budget"] += cost > budget
        counts[key+"_credit_below_budget"] += received < budget
        for label, value in (("gap_input_atoms",gap), ("gap_input_tokens",gap*unit/10**12),
                             ("gap_fraction_of_gross",gap/gross), ("cost_target_atoms",target),
                             ("gap_target_atoms", gap*target/cost if cost else Q(0)),
                             ("smallest_whole_atom_cover",ceil(gap)),
                             ("conservative_whole_atom_bound",max(0,ceil(cap-received)))):
            maxima[key+"_"+label] = max(maxima[key+"_"+label], value)
    check(counts["legs"] == 23282 and counts["cross"] and counts["same"], "incomplete S-3 replay")
    return dict(swaps=counts["legs"]//2, counts=dict(counts),
                maxima={k:dict(exact=str(v), approx=float(v)) for k,v in maxima.items()})


if __name__ == "__main__":
    print(json.dumps(review(Path(sys.argv[1]), Path(sys.argv[2])), indent=2))
