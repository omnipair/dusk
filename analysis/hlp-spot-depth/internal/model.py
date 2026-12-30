"""One constant-product segment at an initial price of one. Amounts in mint atoms."""

from dataclasses import dataclass
from fractions import Fraction

U = 10**6
R = 1_000_000 * U
FEE = 30
BPS = 10_000


def ceil(n, d):
    return -(-n // d)


def net(gross):
    return gross - ceil(gross * FEE, BPS)


def output(x, total):
    return total * x // (total + x)


@dataclass(frozen=True)
class Trade:
    # i and o are the input-target and output-target vaults, respectively.
    x: int
    i: int
    o: int

    def __post_init__(self):
        if not 0 < self.x < R or min(self.i, self.o) < 0:
            raise ValueError("Study domain requires 0 < net < R and nonnegative depths")

    @property
    def total(self):
        return R + self.i + self.o

    @property
    def received(self):
        return output(self.x, self.total)

    def loss(self):
        """Actual deficits at the common hedge fill, before atom rounding."""
        t, x = self.total, self.x
        ix = self.i * x
        return (Fraction(ix * x, R * t - ix),
                Fraction(self.o * x * x * t, (t + x) * ((R + x) * t - ix)))

    def debits(self):
        # Each owner funds only its own rounding, so the ordinary product
        # cannot shrink. Trader output is independently rounded down.
        return tuple(ceil(f.numerator, f.denominator) for f in self.loss())

    def end(self):
        li, lo = self.debits()
        return R + self.x + li, R - self.received + lo

    def direct(self):
        """Proposed deeper endpoint if each vault could hedge at its final mark."""
        t, x = self.total, self.x
        left = R + R * x // t
        right = ceil(R * R, left)
        li = ceil(self.i * x * x, t * t)
        lo = ceil(self.o * x * x, (t + x) ** 2)
        return left, right, li, lo

    def audit(self):
        # Independently reconstruct the common execution price by following
        # the actual two swap legs. No approximation in the cash identities.
        t = Fraction(self.x, self.total)
        s = t / (1 + t)
        initial_i, initial_o = R * (1 + t), R / (1 + t)
        li, lo = self.loss()
        sell_i, sell_o = self.i * t + li, self.o * t
        need_i, need_o = self.i * s, self.o * s - lo
        assert min(sell_i, sell_o, need_i, need_o) >= 0
        price = initial_o / (initial_i + sell_i + sell_o)
        assert sell_i * price == need_i and sell_o * price == need_o
        assert initial_i + sell_i + sell_o == R + self.x + li
        assert initial_o - need_i - need_o == R - self.total * s + lo
        assert (initial_i + sell_i + sell_o) * (initial_o - need_i - need_o) == R**2
        end_i, end_o = self.end()
        assert R**2 <= end_i * end_o < R**2 + 2 * end_i + end_o
        # At a deeper mark, the missing quote has exactly the marked value
        # of the excess base. It remains missing as a token.
        direct_i, direct_o = self.i * t**2, self.o * s**2
        excess = (self.i + self.o) * t + direct_i
        shortage = (self.i + self.o) * s - direct_o
        assert shortage == excess / (1 + t)**2
        assert (shortage > 0) == (self.i + self.o > 0)
        return price, excess, shortage


def best(x, available_i, available_o, cap_i, cap_o):
    """Largest notional per side in this parallel CPMM family, to one atom.

    For fixed added depth h, raising the input sleeve increases its own loss
    and reduces the other sleeve's loss. Test the largest feasible i first.
    Beyond the all-input region, the required output loss increases with h.
    """
    if min(available_i, available_o, cap_i, cap_o) < 0:
        raise ValueError("Negative vault or budget")
    if not 0 < x < R:
        raise ValueError("Net trade outside the study domain")

    def candidate(h):
        t = R + h
        # Rearrange Li <= cap_i. This remains exact for ceil(Li).
        i = min(h, available_i, cap_i * R * t // (x * (x + cap_i)))
        o = h - i
        if o > available_o or o * x * x * t > cap_o * (t + x) * ((R + x) * t - i * x):
            return None
        return Trade(x, i, o)

    low, high = 0, available_i + available_o
    while low < high:
        mid = (low + high + 1) // 2
        if candidate(mid) is None:
            high = mid - 1
        else:
            low = mid
    selected = candidate(low)
    assert selected is not None
    assert low == available_i + available_o or candidate(low + 1) is None
    li, lo = selected.debits()
    assert li <= cap_i and lo <= cap_o
    return selected


def choose(gross, input_vault, output_vault, budget_bps, hold_mark=False, used=(0, 0)):
    """Use only unspent, per-vault principal. Fee income is left untouched."""
    if not 0 <= budget_bps <= BPS or min(used) < 0:
        raise ValueError("Budget out of range")
    cap_i = max(0, input_vault * budget_bps // BPS - used[0])
    cap_o = max(0, output_vault * budget_bps // BPS - used[1])
    return best(net(gross), input_vault, output_vault, 0 if hold_mark else cap_i, cap_o)


def screened(gross, input_vault, output_vault, budget_bps=9, hold_mark=False, used=(0, 0)):
    """Sensitivity only. Keep end-valued losses within the nominal fee.

    Split the ceiling by initial equity, with unused headroom left on its
    original side. Fees themselves still accrue normally and are never spent.
    """
    x = net(gross)
    fee = gross - x
    total = input_vault + output_vault
    if total == 0:
        return Trade(x, 0, 0)
    if min(input_vault, output_vault, *used) < 0 or not 0 <= budget_bps <= BPS:
        raise ValueError("Invalid balance or budget")
    head_i = 0 if hold_mark else fee * input_vault // total
    head_o = (fee - head_i) * R**2 // (R + gross)**2
    cap_i = max(0, input_vault * budget_bps // BPS - used[0])
    cap_o = max(0, output_vault * budget_bps // BPS - used[1])
    trade = best(x, input_vault, output_vault, min(head_i, cap_i), min(head_o, cap_o))
    li, lo = trade.debits()
    left, right = trade.end()
    assert li * right + lo * left <= fee * right
    return trade
