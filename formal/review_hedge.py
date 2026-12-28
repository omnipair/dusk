"""Fixed-mark checks for the optional, test-only installed-hedge replay.

The capture has a separate file per recorder, keyed by the original vector
line. Baseline hashes are from the admission review. Float conversion is for
display only. The local rounding study never changes a recorded result.
"""
from collections import Counter
from fractions import Fraction as Q
from hashlib import sha256
from itertools import product
import json
from math import ceil
from pathlib import Path

from settlement_counts import rescue, ONE, NAD

SIDES = (0, 1)
VECTORS = "7c7285922c765faf51878a8d28709a7427bdfcb3143a4b61a11f87d085d47cff"
SIDECARS = "76d3417ffb80eadd4e1ad7384cb78a8b2e0e3d23e3fa9b4afc8715b8c0edc2f5"


def check(ok, message):
    if not ok:
        raise ValueError(message)


# Unlike the source vectors, these hashes also cover the Rust-reported
# concentrated marks and the frozen offsets omitted by the rational model.
CAPTURES = {
    "hedges": "82adc3a24f53104bf194120d44e077bb7908d13295b2eb9121b01d008acffa4c",
    "adjusted": "c6122726e23beebe5055a698da6773a7382f55ee755bb37904fdf05ea27114cf",
}


def bind(root):
    for pattern, expected in (("*.txt", VECTORS), ("*.tsv", SIDECARS)):
        files = {}
        for path in root.glob("seed[1-4]/" + pattern):
            if path.name.endswith(("-hedges.tsv", "-adjusted.tsv")):
                continue
            key = path.relative_to(root).as_posix()
            if pattern.endswith("tsv"):
                key = key.replace("/", chr(92))  # historical Windows manifest
            files[key] = sha256(path.read_bytes()).hexdigest()
        check(sha256(json.dumps(files, sort_keys=True).encode()).hexdigest() == expected,
              "the vector or installed-ledger baseline changed")


def indexed(path):
    rows = {}
    for raw in path.read_text().splitlines():
        k, *tail = raw.split()
        check(int(k) not in rows, (path, k, "duplicate"))
        rows[int(k)] = tail
    return rows


def records(root):
    for marks in sorted(root.glob("seed[1-4]/*-marks.tsv")):
        stem = marks.name.split("-")[0]
        path = marks.parent
        rows = (path / (stem + ".txt")).read_text().splitlines()
        books = indexed(path / (stem + "-installed.tsv"))
        probes = indexed(path / (stem + "-hedges.tsv"))
        for row, fields in indexed(marks).items():
            mark, decimals, prefix, _, _, *states = fields
            if states == ["Settled", "Settled"]:
                continue
            key = (path.name, stem, row)
            pre, result = rows[row-1].split(" = ")
            family, *args = pre.split()
            args = list(map(int, args))
            if family == "rescue_settled_v2":
                args, _ = rescue(args, list(map(int, result.split())))
            active = [i for i in SIDES if not args[14] & (1 << i) and args[2+i] and states[i] != "Settled"]
            if active:
                check(row in probes, (key, "missing candidate"))
                obs = probes.pop(row)
                check(len(obs) == 32, (key, "failed or incomplete candidate", obs[:2]))
                yield key, Book(args, list(map(int, books[row])), int(mark), active), list(map(int, obs))
        check(not probes, (path, stem, "extra observations", list(probes)[:3]))


class Book:
    def __init__(self, a, b, mark, active):
        self.old = b
        self.active = active
        self.mark = mark
        self.static = a[4]
        self.supply = b[6]
        self.unit = a[5:7]
        self.index = a[7:9]
        self.frozen = [bool(a[14] & (1 << i)) for i in SIDES]
        self.shares = [0 if self.frozen[i] else b[i*13+7] for i in SIDES]
        self.debt = [0 if self.frozen[i] else b[i*13+9] for i in SIDES]
        self.reserve = [b[i*13+5] for i in SIDES]
        self.net = [self.reserve[i] - self.debt[1-i] for i in SIDES]
        self.rate = self.rates(mark)
        self.cost = [(self.reserve[i] + self.reserve[1-i]*self.rate[i])/self.supply for i in SIDES]
        self.equity = [self.shares[i]*self.cost[i] - self.debt[i]*self.rate[i] for i in SIDES]
        self.outside = [self.net[i]-self.equity[i] for i in SIDES]
        check(self.supply == self.static + sum(self.shares) == b[19], "static ownership")
        check(min(self.outside) > 0 and self.static > 0, "no positive outside solution")

    def rates(self, p):
        price = Q(self.unit[0]*p, self.unit[1]*ONE)
        return [1/price, price]

    def leg(self, i, joint, desired=None):
        # Derive conservative input bounds from the exact rational pool.
        j = 1-i
        u, r, t, v = self.unit, self.reserve, self.supply, self.rate
        h, d = self.shares, self.debt
        if not h[i] or (not joint and i not in self.active):
            return h[i], d[i], 0
        books = [self.cost[k]*t*u[k] for k in SIDES]
        e = [int(books[k])*h[k]//t - ceil(d[k]*v[k]*u[k]) for k in SIDES]
        x = (self.net[i] if joint else r[i])*u[i]-e[i]
        y = self.net[j]*u[j] - (e[j] if joint else 0)
        target = Q(e[i]*y//x, u[j]) if desired is None else desired
        # Compare the two reachable principals bracketing the target.
        index = self.index[j]
        below = ceil(Q((int(target)+1)*NAD, index))-1
        nearest = min((below, below+1), key=lambda n: abs(n*index//NAD - target))
        principal = nearest*index//NAD
        change = (principal-d[i])*v[i]*u[i]
        if change >= 0:
            value = int(change)
            mint = value*t//ceil(books[i])
            credit = (value-ceil(Q(mint*ceil(books[i]), t)))//u[i]
            return h[i]+mint, principal, credit
        value = ceil(-change)
        burn = ceil(Q(value*t, int(books[i])))
        credit = (burn*int(books[i])//t-value)//u[i]
        return (h[i]-burn, principal, credit) if burn < h[i] else None

    def state(self, legs):
        h, d, credit = zip(*legs)
        t = self.static + sum(h)
        r = [self.net[i] + d[1-i] - credit[i] for i in SIDES]
        return h, d, credit, t, r

    def limits(self, state, mark):
        h, d, _, t, r = state
        pending = False
        raw = outside = 0
        for i, v in enumerate(self.rates(mark)):
            if not h[i]:
                continue
            j = 1-i
            scale = self.unit[j]
            whole = r[j]*h[i]//t
            limit = ceil(Q(r[j], t)) + ceil(Q(self.index[j], NAD))
            cents = v*self.unit[i]
            value = abs(int(whole*cents)-int(d[i]*cents))
            bound = int(limit*cents) + max(self.unit[i], int(cents)) + 1
            raw += abs(whole-d[i]) > limit
            outside += value > bound
            gap = abs(r[j]*scale*h[i]//t - d[i]*scale)
            pending |= gap > ceil(Q(r[j]*scale, t)) + scale
        return outside, pending, raw

    def verify_value(self, state):
        h, d, credit, t, r = state
        losses = []
        for i, v in enumerate(self.rate):
            k = (r[i]+v*r[1-i])/t
            dust = (d[i]-self.debt[i])*v - (h[i]-self.shares[i])*self.cost[i] - credit[i]
            loss = self.equity[i] - (h[i]*k - d[i]*v + credit[i])
            check(k >= self.cost[i], "static holders diluted")
            check(0 <= dust < 1, "individual remainder above one target atom")
            check(loss == dust-h[i]*(k-self.cost[i]) and loss < 1, "unreconciled value")
            check(h[i]*k >= d[i]*v, "negative principal equity")
            losses.append(loss)
        check(self.static*((r[1]+r[0]*self.rate[1])/t-self.cost[1])
              == losses[0]*self.rate[1]+losses[1], "total marked value")
        return losses

    def ordinary(self, state):
        # Rebuild signed inventory in normalized units. Frozen offsets aren't
        # in the old capture, so only compare this step for unfrozen pairs.
        h, d, _, t, r = state
        u = self.unit
        a = [r[k]*u[k] for k in SIDES]
        inventory = []
        for i in SIDES:
            j = 1-i
            gap = a[j]*h[i]//t - d[i]*u[j]
            converted = int(Q(gap*a[i], a[j]))  # truncate toward zero
            inventory.append(a[i]-d[j]*u[i]-a[i]*h[i]//t-converted)
        return inventory


def refit(point, inventory):
    x, y = point
    a, b = inventory
    check(min(x, y, a, b) > 0, "empty pricing axis")
    if x <= a and y <= b:
        return x, y
    if y*a//x <= b:
        return a, y*a//x
    return x*b//y, b


def intervals(b, prefix):
    # All quantities are in whole token atoms or exact fractions of them.
    v, u, k, e, o = b.rate, b.unit, b.cost, b.equity, b.outside
    high = [k[i] + (1+v[i])/b.static for i in SIDES]
    # Raw fractional gaps. One floor for the normalized prefix claim,
    # or full atom plus independent conversions for the value rule.
    g = []
    for i in SIDES:
        j = 1-i
        step = ceil(high[j])+ceil(Q(b.index[j], NAD))
        g.append(high[j]+1+Q(2,u[j]) if prefix else step+1+(max(1,v[i])+Q(2,u[i]))/v[i])
    # N*reserve_i/supply = outside_i + loss_i + v_i*gap_i - gap_j.
    # Loss is bounded by one own atom and gain by one peer atom.
    lo = [o[i]-v[i]-v[i]*g[i]-g[1-i] for i in SIDES]
    hi = [o[i]+1+v[i]*g[i]+g[1-i] for i in SIDES]
    if min(lo) <= 0:
        return None
    # debt_i = own_claim_i * reserve_j/reserve_i - gap_i
    bounds = []
    for i in SIDES:
        j = 1-i
        cl = max(0,e[i]-1-ceil(k[i]+Q(1,u[i]))-v[i]*g[i])
        ch = e[i]+v[i]+v[i]*g[i]
        low = cl*lo[j]/hi[i]-g[i]
        high = ch*hi[j]/lo[i]+g[i]
        bounds.append((low, high))
    return g, lo, hi, bounds


def prefix_overlap(b, i, leg, low, high):
    """Can any other vault size satisfy both necessary prefix inequalities?

    A single coarse debt fixes this leg entirely. For the peer, A is reserve
    before its debt, B is supply before its shares. Its exact gap numerator
    is h*A - d*B. Its prefix test requires abs(h*A - d*B) <= A+d+C*(B+h).
    Bound h using the credit cap and old cost per share. A relaxed bound can
    keep an infeasible candidate, but must never discard a valid one.
    """
    j = 1-i
    own, debt, credit = leg
    y = b.net[j]
    a = b.net[i]-credit
    base = b.static+own
    c = 1 + Q(2, b.unit[i])
    v, k, e = b.rate[j], b.cost[j], b.equity[j]
    max_credit = int(k + Q(1, b.unit[j]))
    # e + v*d - max_credit - 1 <= h*k <= e + v*d
    denom = k*base - v*a
    width = k + v*c
    if denom > width and a > c:
        low = max(low, ((e-max_credit-1)*(a-c)-k*(a+c*base))/(denom+width))
        high = min(high, (e*(a+c)+k*(a+c*base))/(denom-width))
    hmin = max(0, ceil((e+max(0, low)*v-max_credit-1)/k))
    hmax = int((e+high*v)/k)
    if low > high or hmin > hmax:
        return False
    unit_error = 1 + Q(2, b.unit[j])
    diff_min = own*(y-max_credit)-debt*(b.static+hmax)
    diff_max = own*y-debt*(b.static+hmin)
    limit = y+debt+unit_error*(base+hmax)
    if diff_min > limit or diff_max < -limit:
        return False
    if base <= 1 or hmax-hmin >= 2000:
        return True  # no exclusion based on a truncated enumeration
    for hold in range(hmin, hmax+1):
        total = hold+base
        if abs(own*y-debt*(b.static+hold)) > y+debt+unit_error*total+own*max_credit:
            continue
        at_least = (hold*a-a-c*total)/(base+1)
        at_most = (hold*a+a+c*total)/(base-1)
        lower = reverse(b, j, hold)
        upper = reverse(b, j, hold+1)-1
        if (lower <= upper and lower*b.index[i]//NAD <= at_most
                and upper*b.index[i]//NAD >= at_least):
            return True
    return False


def possible(b):
    """An empty exhaustive interval on either leg is an exclusion.
    A skipped interval or a failed bounded search is never an exclusion.
    """
    proof = intervals(b, True)
    if not proof or any(b.frozen) or not all(b.shares):
        return
    _, _, _, bounds = proof
    for i in SIDES:
        j = 1-i
        index = b.index[j]
        low, high = bounds[i]
        first = max(0, ceil(Q(ceil(low)*NAD, index)))
        stop = ceil(Q((int(high)+1)*NAD, index))
        if stop-first > 1000:
            continue
        feasible = []
        for n in range(first, stop):
            debt = n*index//NAD
            leg = b.leg(i, True, Q(debt))
            if leg and prefix_overlap(b, i, leg, *bounds[j]):
                feasible.append(debt)
        yield i, feasible


def reverse(b, i, hold):
    """First debt share count that installs at least this many srLP shares."""
    t = b.supply
    shares = hold-b.shares[i]
    k = b.cost[i]*t*b.unit[i]
    value = ceil(Q(shares*(int(k) if shares < 0 else ceil(k)), t))
    raw = b.debt[i]+ceil(value/(b.unit[i]*b.rate[i]))
    return max(0, ceil(Q(raw*NAD, b.index[1-i])))


def adjust(b, i, d):
    """Search around the continuous solution for the peer, then test both."""
    j = 1-i
    coarse = b.leg(i, True, Q(d))
    own, _, credit = coarse
    denom = b.cost[j]*(b.static+own)-b.rate[j]*(b.net[i]-credit)
    if denom <= 0:
        return
    aim = b.equity[j]*(b.net[i]-credit)/denom
    want = (b.equity[j]+b.rate[j]*aim)/b.cost[j]
    for h in range(max(1, int(want)-6), int(want)+7):
        a = reverse(b, j, h)
        z = reverse(b, j, h+1)-1
        if a > z:
            continue
        attempt = Q(h*(b.net[i]-credit), b.static+own)
        best = max(a, min(z, int(attempt*NAD/b.index[i])))
        for k in {a, z, best, min(z, best+1)}:
            peer = b.leg(j, True, Q(k*b.index[i]//NAD))
            if not peer:
                continue
            check(peer[0] == h, "debt inverse")
            pair = (coarse, peer) if i == 0 else (peer, coarse)
            state = b.state(pair)
            if not any(b.limits(state, b.mark)[:2]):
                b.verify_value(state)
                yield pair


def alternative(b):
    # Minimize the largest normalized residual among the witnesses, with
    # deterministic ties. This is an offline study, not a runtime search.
    choices = set()
    failed = False
    for i, feasible in possible(b):
        # Only this complete, necessary-condition check can reject a leg.
        if not feasible:
            failed = True
        for debt in feasible:
            choices.update(adjust(b,i,debt))
    if failed:
        check(not choices, "excluded a valid witness")
        return None
    check(choices, "undecided prefix case")
    def score(pair):
        h,d,_,t,r = b.state(pair)
        residual = [Q(abs(h[i]*r[1-i]-d[i]*t), r[1-i]+t) for i in SIDES]
        return max(residual), sum(residual), pair
    return min(choices, key=score)


def depth_witness(b, point):
    """Upper bound on the priceable quote axis in the worst recorded case.
    Use the value limit alone at the installed mark. Relax the separate
    srLP prefix requirement, so this bound also applies with that flag set.
    """
    gap, lo, hi, bounds = intervals(b, False)
    u, v = b.unit, b.rate[1]
    ratio = hi[1]/lo[0]
    check(ratio < v, "reserve ratio crosses spot")
    # R_quote <= net_quote + max base-vault principal.
    min_claim = b.equity[1] - 1 - int(b.cost[1]+Q(1, u[1])) - v*gap[1]
    min_owned = min_claim / (b.net[1]+bounds[0][1])
    check(0 < min_owned <= 1, "no ownership floor")
    # Own normalized claim and converted value can each floor once.
    # The normalized opposite claim can lose another 1/u_base atom.
    integer = Q(2, u[1])+ratio/u[0]
    upper = b.outside[1] + (1-min_owned) + gap[1]*v + integer
    old = Q(point[1], u[1])
    check(upper < old, "old depth not excluded")
    return dict(old=float(old), perfect_match=float(b.outside[1]),
                max_supported=float(upper), min_drop_pct=float(100*(1-upper/old)))


def loans(root, found):
    for marks in sorted(root.glob("seed[1-4]/*-marks.tsv")):
        stem = marks.name.split("-")[0]
        path = marks.parent / (stem+".loans")
        text = "".join(f"{row} {legs[0][1]} {legs[1][1]}\n"
                       for (seed, name, row), legs in sorted(found.items())
                       if seed == marks.parent.name and name == stem)
        path.write_text(text)


def verify(b, obs, pair, stats):
    method, p, price, x, y, xx, yy, valid, valid_after, supply, *tail = obs
    check(valid == valid_after == 1 and p == b.mark and price > 0, "book or mark")
    check(len(tail) == 22, "incomplete snapshot")
    inventory = tail[18:20]
    state = b.state(pair)
    h, d, credit, t, r = state
    check(supply == t, "total supply")
    for i in SIDES:
        vault, ds, principal, paid, curve, cash, live, credited, pending = tail[9*i:9*i+9]
        old = b.old[13*i:13*i+13]
        if b.frozen[i]:
            check([vault, ds, principal] == old[7:10], "frozen vault changed")
        else:
            check((vault, principal) == (h[i], d[i]), "held shares or principal")
            check(ds*b.index[1-i]//NAD == principal, "indexed debt")
        check(paid == credit[i] and curve == r[i], "reserve reconciliation")
        check((cash, pending) == (old[12], old[11]), "cash or protocol payment")
        check(live == old[0] + d[1-i]-b.debt[1-i] and credited == old[3]+paid,
              "live reserve or fee ledger")
    if not any(b.frozen):
        check(inventory == b.ordinary(state), "ordinary inventory")
    check(refit((x, y), inventory) == (xx, yy) and 0 < xx <= x and 0 < yy <= y,
          "executable depth")
    check(abs(x*yy-y*xx) < max(x, y), "off price ray")
    original = b.state(list(zip(b.shares, b.debt, (0, 0))))
    before, prefix, _ = b.limits(original, p)
    outside, after, raw = b.limits(state, price)
    check(prefix == tail[-2] and after == tail[-1] and before >= len(b.active), "prefix or original")
    check(not outside and not b.limits(state, p)[0], "post-hedge value allowance")
    losses = b.verify_value(state)
    for i, v in enumerate(b.rates(price)):
        old = (b.reserve[i]+b.reserve[1-i]*v)/b.supply
        new = (r[i]+r[1-i]*v)/t
        check(new >= old, "static value at final mark")
        check(h[i]*new-d[i]*v+credit[i]+1 > b.shares[i]*old-b.debt[i]*v,
              "holder value at final mark")
    stats["plans"] += 1
    stats["active_residuals"] += len(b.active)
    stats["original_prefix"] += prefix
    stats["remaining_prefix"] += after
    stats["whole_atom_diagnostic"] += raw
    if method != 3:
        stats["dual"] += method == 1
        stats["single"] += method == 0
        stats["alternate"] += method == 2
    stats["frozen_peers"] += any(b.frozen)
    stats["smaller_point"] += (x, y) != (xx, yy)
    stats["mark_changed"] += price != p
    stats["max_price_ppb"] = max(stats["max_price_ppb"], abs(price-p)*10**9/p)
    stats["max_drop_pct"] = max(stats["max_drop_pct"], 100*(x-xx)/x, 100*(y-yy)/y)
    stats["max_loss_target_atoms"] = max(stats["max_loss_target_atoms"], float(max(losses)))


def runtime_pair(book):
    """Recompute the bounded search from fixed-mark rational claims.
    Each of these fixture legs has fully live credits. No witness from
    the earlier, unbounded study is supplied to this calculation.
    """
    def candidates():
        joint = [book.leg(i, True) for i in SIDES]
        yield "joint", joint
        if len(book.active) != 1 or not all(book.shares):
            return
        yield "single", [book.leg(i, False) for i in SIDES]
        for i in SIDES:
            j = 1-i
            u, v = book.unit, book.rate
            pool = int(book.cost[i]*book.supply*u[i])
            equity = pool*book.shares[i]//book.supply-ceil(v[i]*u[i]*book.debt[i])
            other = book.net[j]-joint[j][2]
            count = book.static+joint[j][0]
            denom = pool*count//book.supply-int(other*v[i]*u[i])
            if denom <= 0:
                continue
            target = Q(equity*other*u[j]//denom, u[j])
            pair = joint.copy()
            pair[i] = book.leg(i, True, target)
            yield "conditional", pair.copy()
            for _ in range(2):
                if pair[i] is None:
                    break
                target = Q(pair[i][0]*other, count)
                pair[i] = book.leg(i, True, target)
                yield "fixed", pair.copy()

    fallback = None
    for label, pair in candidates():
        if None in pair:
            continue
        state = book.state(pair)
        if min(state[-1]) <= 0:
            continue
        outside, pending, _ = book.limits(state, book.mark)
        if outside:
            continue
        if not pending:
            return label, pair
        if fallback is None:
            fallback = label, pair
    check(fallback is not None, "no viable candidate")
    return fallback


def compare_bounded(root):
    stats, methods, remaining = Counter(), Counter(), []
    rows = {}
    for f in root.glob("seed[1-4]/*.matched"):
        for k, values in indexed(f).items():
            rows[(f.parent.name, f.stem, k)] = values
    for key, book, original in records(root):
        result = rows.pop(key, None)
        check(result and len(result) == 32, (key, "missing bounded result", result))
        obs = list(map(int, result))
        check(obs[0] == 3 and obs[3:5] == original[3:5], (key, "wrong starting point"))
        method, pair = runtime_pair(book)
        try:
            verify(book, obs, pair, stats)
        except ValueError as error:
            raise ValueError((key, method, str(error))) from error
        methods[method] += 1
        if obs[-1]:
            remaining.append(key)
    check(not rows, "unexpected bounded results")
    return dict(checks=stats, methods=methods, prefix=remaining)


def review(root, prepare=False):
    bind(root)
    first, last = Counter(), Counter()
    found, blocked, depth = {}, [], {}
    adjusted = {}
    if not prepare:
        for f in root.glob("seed[1-4]/*-adjusted.tsv"):
            for k, fields in indexed(f).items():
                adjusted[(f.parent.name, f.name.split("-")[0], k)] = list(map(int, fields))
    for key, b, obs in records(root):
        check(obs[0] in SIDES, (key, "unexpected method"))
        pair = [b.leg(i, obs[0]) for i in SIDES]
        verify(b, obs, pair, first)
        if key == ("seed1", "positions", 9356):
            depth = depth_witness(b, obs[3:5])
        if obs[-1]:
            candidate = alternative(b)
            if candidate is None:
                blocked.append(key)
            else:
                found[key] = candidate
        if not prepare:
            trial = adjusted.pop(key, None)
            check(trial is not None, (key, "missing adjusted snapshot"))
            check(trial[0] == 2 and trial[1] == obs[1] and trial[3:5] == obs[3:5]
                  if key in found else trial == obs, (key, "unpaired replay"))
            verify(b, trial, found.get(key, pair), last)
            check(bool(trial[-1]) == (key in blocked), (key, "prefix status"))
    check(not adjusted, "unmatched adjusted snapshots")
    check((first["plans"], first["active_residuals"], len(found), len(blocked)) == (114,115,20,8)
          and depth, "incomplete reviewed corpus")
    for kind, expected in CAPTURES.items():
        if prepare and kind == "adjusted":
            continue
        files = {p.relative_to(root).as_posix(): sha256(p.read_bytes()).hexdigest()
                 for p in root.glob("seed[1-4]/*-" + kind + ".tsv")}
        check(sha256(json.dumps(files, sort_keys=True).encode()).hexdigest() == expected,
              ("unreviewed capture", kind))
    if prepare:
        loans(root, found)
    bounded = compare_bounded(root)
    check(bounded["prefix"] == blocked, "bounded solution differs on LP eligibility")
    return dict(initial=first, replay=last, prefix_required=blocked, depth_bound=depth,
                integrated=bounded)


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--record", action="store_true", help="Run both test captures before review")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1] / "target" / "fv" / "hedge"
    if args.record:
        import os
        import verify_local
        verify_local.WORK = root
        root.mkdir(parents=True, exist_ok=True)
        for stage, kind in (("1", "hedges"), ("2", "adjusted")):
            # Windows may preserve mtime on recreating a zero-length file.
            # Empty files have no evidence to reuse. Their expected membership
            # and absence of missing rows are checked by bind / records / review.
            previous = {p: p.stat().st_mtime_ns for p in root.glob("seed[1-4]/*-" + kind + ".tsv")
                        if p.stat().st_size}
            os.environ["DUSK_FV_HEDGE"] = stage
            verify_local.record()
            check(all(p.stat().st_mtime_ns != old for p, old in previous.items()), "stale " + kind)
            if stage == "1":
                review(root, prepare=True)
    print(json.dumps(review(root), indent=2))
