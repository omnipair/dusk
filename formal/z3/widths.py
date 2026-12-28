#!/usr/bin/env python3
"""Z3 proofs that no value silently loses bits.

Curve's 2026 withdrawal bug was one unchecked multiplication that wrapped in a narrow range of
inputs. Dusk's release build aborts when `+ - * /` overflow, which leaves narrowing casts, sign
casts, left shifts and `wrapping_*` calls. `sites.py` lists all of them. This file proves, for
each function that the Lean project does not already cover at machine width, that

  * a cast, a shift or a wrapping step never changes the value it is given, and
  * the plain arithmetic that a proof writes out fits its type, so that step cannot abort.
    Arithmetic elsewhere in the function is not covered: there an overflow is an error, not a
    wrong value.

The models are written by hand. `sites.py` fails when the code of a listed function changes, and
constants are read from the source, so a model cannot silently go stale.

A proof may assume only what the code has checked by that point (`guard`), and bounds that come
from a type, a constant, the callers or a named theorem (`fact`). Z3 must then find no input that
breaks the claim. Every proof is also checked for contradictory assumptions, which would prove
anything.

    python3 widths.py                 prove everything
    python3 widths.py --guards        also delete each guard in turn and show what breaks
    python3 widths.py split carry     only functions whose name contains one of the words
"""

import argparse
import functools
import pathlib
import re
import sys
import time

from z3 import (
    And, BitVec, BitVecVal, Concat, Extract, If, Implies, Int, IntVal, LShR, Not, Or, Solver, UGE, UGT, ULE, ULT,
    sat, unknown, unsat,
)

SOURCE = pathlib.Path(__file__).resolve().parents[2] / "programs/dusk/src"
U16, U32, U64, U128 = 2**16, 2**32, 2**64, 2**128
TIMEOUT_MS = 60_000


@functools.cache
def constant(name, file="constants.rs"):
    """An integer constant, read from the source so that the proofs follow a change."""
    found = re.search(rf"\bconst {name}: \w+ =([^;]+);", (SOURCE / file).read_text())
    if not found:
        sys.exit(f"{file} has no constant {name}")
    text = re.sub(r"\b(\d[\d_]*?)_?(?:[iu](?:8|16|32|64|128|size))\b", r"\1", found.group(1))
    text = re.sub(r"\bas \w+", "", text).replace("/", "//")
    text = re.sub(r"\b[A-Z][A-Z0-9_]+\b", lambda other: f"({other_constant(other.group(), file)})", text)
    assert re.fullmatch(r"[\d_\s()+\-*/<]+", text), text
    return eval(text)


def other_constant(name, file):
    here = re.search(rf"\bconst {name}: ", (SOURCE / file).read_text())
    return constant(name, file if here else "constants.rs")


NAD = constant("NAD")
BPS = constant("BPS_DENOMINATOR")
INTERVAL = "math/op_gamm/interval.rs"
ONE_Q56 = constant("ONE", INTERVAL)
LN2_Q56 = constant("LN2_LO", INTERVAL)
MAX_FACTOR = constant("MAX_COLLATERAL_FACTOR_BPS")

PROOFS = {}


def proof(file, function):
    def register(body):
        assert (file, function) not in PROOFS, function
        PROOFS[file, function] = body
        return body

    return register


class Failed(Exception):
    pass


class Machine:
    """One function: its inputs, what its code has checked, and what must hold."""

    def __init__(self, skip=None):
        self.facts = []
        self.guards = []
        self.claims = 0
        self.skip = skip
        self.fresh = 0

    # Inputs.

    def unsigned(self, names, bound):
        return self._inputs(names, 0, bound)

    def signed(self, names, bits):
        return self._inputs(names, -(2 ** (bits - 1)), 2 ** (bits - 1))

    def _inputs(self, names, low, high):
        values = [Int(name) for name in names.split()]
        for value in values:
            self.facts += [low <= value, value < high]
        return values[0] if len(values) == 1 else values

    # Assumptions.

    def guard(self, condition, text):
        """A check the code makes before the site."""
        self.guards.append(text)
        if self.skip != text:
            self.facts.append(condition)

    def fact(self, condition, text):
        """A bound from a type, a constant, a caller or a theorem, named in `text`."""
        assert text
        self.facts.append(condition)

    # Machine operations on unbounded integers.

    def divide(self, value, divisor):
        """Floor division of nonnegative values, as quotient and remainder."""
        self.holds(And(value >= 0, divisor > 0), "division is defined")
        self.fresh += 1
        quotient, remainder = Int(f"q{self.fresh}"), Int(f"r{self.fresh}")
        self.facts += [value == quotient * divisor + remainder, 0 <= remainder, remainder < divisor, quotient >= 0]
        return quotient, remainder

    # Claims.

    def holds(self, claim, text):
        solver = Solver()
        solver.set("timeout", TIMEOUT_MS)
        solver.add(self.facts)
        solver.add(Not(claim))
        result = solver.check()
        if result == sat:
            model = solver.model()
            shown = ", ".join(f"{d} = {model[d]}" for d in model.decls() if not d.name().startswith(("q", "r")))
            raise Failed(f"{text}: {shown}")
        if result == unknown:
            raise Failed(f"{text}: Z3 gave up ({solver.reason_unknown()})")
        self.claims += 1
        self.facts.append(claim)

    def fits(self, value, bound, text):
        self.holds(And(0 <= value, value < bound), text)

    def fits_signed(self, value, bits, text):
        self.holds(And(-(2 ** (bits - 1)) <= value, value < 2 ** (bits - 1)), text)

    def consistent(self):
        solver = Solver()
        solver.set("timeout", TIMEOUT_MS)
        solver.add(self.facts)
        if solver.check() != sat:
            raise Failed("the assumptions were not shown to be satisfiable")


def minimum(a, b):
    return If(a <= b, a, b)


def maximum(a, b):
    return If(a >= b, a, b)


def saturated_subtrahend(m, text):
    """`x.saturating_sub(a.saturating_add(b))` for u64 values is `x - (a + b)` floored at zero:
    past u64::MAX both give zero."""
    x, a, b = m.unsigned("x a b", U64)
    exact = maximum(x - (a + b), 0)
    m.holds(maximum(x - minimum(a + b, U64 - 1), 0) == exact, text)


def bounded_minimum(machine, value, limit, bound, text):
    """`value.min(limit) as narrower`, where the limit itself fits."""
    machine.fits(minimum(value, limit), bound, text)


# --- heap.rs -------------------------------------------------------------------------------------

HEAP_START = 0x3_0000_0000
HEAP_MAX = constant("MAX_HEAP_BYTES", "heap.rs")


@proof("heap.rs", "alloc")
def alloc(m):
    position, size, mask = BitVec("position", 64), BitVec("size", 64), BitVec("mask", 64)
    wide = lambda v: Concat(BitVecVal(0, 8), v)
    m.fact(And(UGT(position, HEAP_START), ULE(position, HEAP_START + HEAP_MAX)), "the cursor stays in the heap")
    m.fact(mask & (mask + 1) == 0, "an alignment is a power of two")
    m.fact(ULE(wide(size) + wide(mask), 2**63 - 1), "Layout: a rounded-up size is at most isize::MAX")
    begin = (position + mask) & ~mask
    end = begin + size
    m.holds(wide(position + mask) == wide(position) + wide(mask), "position + mask does not wrap")
    m.holds(And(UGE(begin, position), ULE(begin, position + mask)), "the block starts at or after the cursor")
    m.holds(begin & mask == 0, "the block is aligned")
    m.holds(wide(end) == wide(begin) + wide(size), "begin + size does not wrap")
    m.holds(UGT(end, 0), "end - 1 does not wrap")


@proof("heap.rs", "realloc")
def realloc(m):
    pointer, size, new_size = BitVec("pointer", 64), BitVec("size", 64), BitVec("new_size", 64)
    wide = lambda v: Concat(BitVecVal(0, 8), v)
    m.fact(And(UGT(pointer, HEAP_START), ULE(pointer, HEAP_START + HEAP_MAX)), "the block came from this allocator")
    m.fact(And(ULE(size, 2**63 - 1), ULE(new_size, 2**63 - 1)), "GlobalAlloc: sizes are at most isize::MAX")
    m.holds(wide(pointer + size) == wide(pointer) + wide(size), "pointer + size does not wrap")
    m.holds(wide(pointer + new_size) == wide(pointer) + wide(new_size), "pointer + new_size does not wrap")
    m.holds(UGT(pointer + new_size, 0), "end - 1 does not wrap")


# --- math ----------------------------------------------------------------------------------------


@proof("math/arithmetic.rs", "taylor_exp")
def taylor_exp(m):
    x = m.signed("x", 64)
    scale = m.unsigned("scale", U64)
    m.fact(And(x <= 0, x > -(2**63)), "both callers negate a value in 0..=i64::MAX")
    m.fact(scale == NAD, "both callers pass NAD")
    absolute = -x
    m.fits_signed(absolute, 64, "-x")
    reduced, _ = m.divide(absolute, IntVal(10))
    m.fits(reduced, U128, "reduced_x as u128")
    # Terms are nonnegative and the additions saturate, so the sum never drops below its start.
    total, result = m.unsigned("total result", U128)
    m.fact(total >= scale, "the series starts at `scale` and only adds")
    m.fact(result >= scale, "induction: the running power is at least `scale`")
    product, _ = m.divide(result * total, scale)
    m.holds(product >= scale, "one more factor keeps the power at least `scale`")
    # `div_rem_native` divides exactly (its proof below).
    reciprocal, _ = m.divide(scale * scale, result)
    m.fits(scale * scale, U128, "scale * scale")
    m.holds(reciprocal <= scale, "the reciprocal is at most one")
    m.fits(If(x < 0, reciprocal, scale), U64, "result as u64")


# --- math/arithmetic.rs: words instead of u128 division ------------------------------------------
#
# SBF has no 128-bit division and no high multiply, so these functions work on 64- and 32-bit words.
# Their wrapping steps and dropped high bits are right only because of what the callers pass, so
# each proof ends with the exact result (quotient times divisor plus remainder), the callers' proofs
# assume only that, and each caller proves the condition its callee needs.

LOG_SHIFTS = range(64)


def wrapped(m, value, bits, exact, text):
    """A chain of wrapping steps computes `value` modulo 2^bits. It is `exact` when that fits."""
    m.fresh += 1
    result, turns = Int(f"w{m.fresh}"), Int(f"k{m.fresh}")
    m.facts += [0 <= result, result < 2**bits, result == value - turns * 2**bits]
    m.holds(result == exact, text)
    return result


def per_shift(m, shifts, body):
    """`body` once per value of a leading-zeros count. Each count gets its own machine, so the
    power of two is a constant and the arithmetic stays linear."""
    for shift in shifts:
        n = Machine()
        body(n, shift)
        n.consistent()
        m.claims += n.claims


def divided(m, value, divisor, text, below=None, when=True):
    """Quotient and remainder that a division function returns, as its own proof states them, on
    the branch `when` that calls it."""
    m.fresh += 1
    quotient, remainder = Int(f"q{m.fresh}"), Int(f"r{m.fresh}")
    bound = True if below is None else quotient < below
    exact = And(quotient >= 0, 0 <= remainder, remainder < divisor, quotient * divisor + remainder == value, bound)
    m.fact(Implies(when, exact), text)
    return quotient, remainder


def words(m, value, text):
    """`(value >> 64) as u64` and `value as u64`: the high word fits, the low one is what is kept."""
    high, low = m.divide(value, IntVal(U64))
    m.fits(high, U64, text)
    return high, low


@proof("math/arithmetic.rs", "-")
def arithmetic_constants(m):
    decimal_tables()
    for power in range(39):
        n = Machine()
        scale = IntVal(10**power)
        n.guard(scale <= U64 - 1, "if DECIMAL_SCALES[i] <= u64::MAX as u128")
        n.fits(scale, U64, f"DECIMAL_SCALES[{power}] as u64")
        if 10**power < U64:
            n.consistent()
        m.claims += n.claims
    m.fits(IntVal(2**32), U64, "BASE = 1 << 32")


@proof("math/arithmetic.rs", "distribute_growth_q64")
def distribute_growth_q64(m):
    amount, prior = m.unsigned("amount prior", U64)
    m.fits(amount * U64, U128, "u128::from(amount) << 64")
    m.fits(amount * U64 + prior, U128, "| prior fills the empty low word")


def decimal_tables():
    """The model of DECIMAL_SCALES and NATIVE_AMOUNTS below: fail if their definitions change."""
    text = (SOURCE / "math/arithmetic.rs").read_text()
    for line in (
        "const DECIMAL_SCALES: [u128; 39] = {",
        "scales[i] = scales[i - 1] * 10;",
        "const NATIVE_AMOUNTS: [u64; 39] = {",
        "if DECIMAL_SCALES[i] <= u64::MAX as u128 {",
        "amounts[i] = u64::MAX / DECIMAL_SCALES[i] as u64;",
    ):
        if line not in text:
            raise Failed(f"math/arithmetic.rs no longer has `{line}`: update the model")


@proof("math/arithmetic.rs", "rescale_amount")
def rescale_amount(m):
    decimal_tables()
    for power in range(1, 39):
        n = Machine()
        scale = 10**power
        native = (U64 - 1) // scale if scale <= U64 - 1 else 0
        amount = n.unsigned("amount", U128)
        n.guard(amount > 0, "amount == 0 returns")
        n.guard(amount <= native, "amount <= NATIVE_AMOUNTS[power]")
        n.fits(amount, U64, "amount as u64")
        n.fits(IntVal(scale), U64, "scale as u64")
        n.fits(amount * scale, U64, "the u64 product does not wrap")
        if native:
            n.consistent()
        m.claims += n.claims


def narrow_divisor(m):
    """`div_rem_u64` for a divisor below 2^32: two native divisions of 32-bit digits."""
    n = m.unsigned("n", U128)
    divisor = m.unsigned("divisor", U64)
    m.guard(divisor <= U32 - 1, "divisor <= u32::MAX")
    high, low = words(m, n, "(n >> 64) as u64, and n as u64 keeps the low word")
    m.fact(high < divisor, "every caller passes a high word below the divisor, and proves it")
    m.fits(high * U32, U64, "high << 32")
    top, bottom = m.divide(low, IntVal(U32))
    upper = high * U32 + top
    first, rest = m.divide(upper, divisor)
    m.fits(rest * U32, U64, "(upper % divisor) << 32")
    lower = rest * U32 + bottom
    second, remainder = m.divide(lower, divisor)
    m.holds(first < U32, "upper / divisor is below 2^32")
    m.fits(first * U32, U64, "(upper / divisor) << 32")
    m.holds(second < U32, "lower / divisor is below 2^32, so the two digits do not overlap")
    m.holds((first * U32 + second) * divisor + remainder == n, "quotient and remainder are exact")


def normalized_digits(m):
    """`div_rem_u64` for a divisor of 2^32 or more, after normalization: two base-2^32 digits."""
    v, upper, lower = m.unsigned("v upper lower", U64)
    m.fact(v >= 2**63, "leading_zeros: the shifted divisor has its top bit set")
    m.fact(upper < v, "the normalized high word is below the normalized divisor, proved per shift")
    v1, v0 = m.divide(v, IntVal(U32))
    u1, u0 = m.divide(lower, IntVal(U32))

    def digit(top, following, name):
        m.holds(
            And(v1 >= 2**31, v1 < U32, v0 < U32, top < v1 * U32 + v0, following < U32),
            f"Dusk.digit_eq applies to {name}",
        )
        q = Int(name)
        m.fact(
            And(q >= 0, q * v <= top * U32 + following, top * U32 + following < (q + 1) * v),
            "Dusk.digit_eq: the digit closure returns the true digit, its checked steps never abort",
        )
        m.holds(q < U32, f"{name} is below 2^32")
        return q

    q1 = digit(upper, u1, "q1")
    middle = upper * U32 + u1 - q1 * v
    middle = wrapped(m, middle, 64, middle, "the three wrapping steps give the exact partial remainder")
    m.holds(middle < v, "the partial remainder is below the divisor")
    q0 = digit(middle, u0, "q0")
    rest = middle * U32 + u0 - q0 * v
    rest = wrapped(m, rest, 64, rest, "the three wrapping steps give the exact remainder")
    m.holds(rest < v, "the remainder is below the divisor")
    m.fits(q1 * U32, U64, "q1 << 32, and q0 fills the empty low half")
    m.holds((q1 * U32 + q0) * v + rest == upper * U64 + lower, "quotient and remainder are exact")


def normalized_words(m, shift):
    """`div_rem_u64`: the normalization by `shift` and the remainder's way back."""
    power, rest_power = 2**shift, 2 ** (64 - shift)
    n = m.unsigned("n", U128)
    divisor = m.unsigned("divisor", U64)
    m.guard(divisor >= U32, "divisor <= u32::MAX takes the other branch")
    m.fact(And(2**63 <= divisor * power, divisor * power < U64), f"leading_zeros() == {shift}")
    m.fits(divisor * power, U64, "divisor << shift keeps every bit")
    high, low = words(m, n, "(n >> 64) as u64, and n as u64 keeps the low word")
    m.fact(high < divisor, "every caller passes a high word below the divisor, and proves it")
    m.fits(high * power, U64, "high << shift keeps every bit")
    top, bottom = m.divide(low, IntVal(rest_power))
    m.holds(top < power, "low >> (64 - shift) fills only the bits the shift emptied")
    upper, lower = high * power + top, bottom * power
    m.fits(lower, U64, "low << shift")
    m.holds(upper * U64 + lower == n * power, "low << shift drops only the bits that `upper` took")
    m.holds(upper < divisor * power, "the normalized high word is below the normalized divisor")
    quotient, remainder = divided(m, upper * U64 + lower, divisor * power, "the digits, proved above", U64)
    m.holds(remainder == power * (n - quotient * divisor), "the normalized remainder has `shift` zero bits")
    m.holds(And(n - quotient * divisor >= 0, n - quotient * divisor < divisor), "remainder >> shift is exact")


@proof("math/arithmetic.rs", "div_rem_u64")
def div_rem_u64(m):
    narrow_divisor(m)
    n = Machine()
    normalized_digits(n)
    n.consistent()
    m.claims += n.claims
    per_shift(m, range(32), normalized_words)


@proof("math/arithmetic.rs", "div_rem_digit")
def div_rem_digit(m):
    rest, divisor = m.unsigned("rest divisor", U128)
    following = m.unsigned("next", U64)
    m.fact(divisor >= 2**127, "both callers pass a divisor with its top bit set, and prove it")
    m.fact(rest < divisor, "both callers pass rest below the divisor, and prove it")
    d1, d0 = words(m, divisor, "(divisor >> 64) as u64, and divisor as u64 keeps the low word")
    r1, r0 = words(m, rest, "(rest >> 64) as u64, and rest as u64 keeps the low word")
    capped = r1 >= d1
    m.fits(r0 + d1, U128, "rest as u64 + d1")
    m.holds(Implies(Not(capped), r1 < d1), "div_rem_u64 gets a high word below the divisor")
    estimate, left = divided(m, rest, d1, "div_rem_u64, proved above", U64, when=Not(capped))
    quotient = If(capped, U64 - 1, estimate)
    partial = If(capped, r0 + d1, left)
    m.holds(quotient * d1 + partial == rest, "the estimate and its partial remainder make up rest")
    product = quotient * d0
    m.holds(product < U128, "the product of two u64 values, exact by Dusk.wideningMul_eq")
    target = rest * U64 + following
    m.holds((quotient + 1) * divisor > target, "the estimate is not below the true digit")
    for step in ("first", "second"):
        test = And(partial <= U64 - 1, product > partial * U64 + following)
        m.holds(Implies(partial <= U64 - 1, partial * U64 + following < U128), f"partial << 64 | next is exact ({step} test)")
        m.holds(Implies(test, And(quotient >= 1, product >= d0, partial + d1 < U128)), f"the {step} step cannot abort")
        m.holds(Implies(test, quotient * divisor > target), f"the {step} step lowers an estimate above the digit")
        quotient = If(test, quotient - 1, quotient)
        partial = If(test, partial + d1, partial)
        product = If(test, product - d0, product)
    m.holds(Not(And(partial <= U64 - 1, product > partial * U64 + following)), "the loop ends within two steps")
    m.holds(quotient * divisor <= target, "the final estimate is the true digit")
    exact = target - quotient * divisor
    m.holds(And(exact >= 0, exact < divisor), "the true remainder is below the divisor")
    # Past u64::MAX, `partial << 64` drops high bits: it is partial * 2^64 modulo 2^128.
    m.fresh += 1
    shifted, turns = Int(f"s{m.fresh}"), Int(f"t{m.fresh}")
    m.facts += [0 <= shifted, shifted < U128, shifted == partial * U64 - turns * U128]
    m.fits(shifted + following, U128, "| next fills the empty low word")
    wrapped(m, shifted + following - product, 128, exact, "the shift and the wrapping subtraction give the exact remainder")


@proof("math/arithmetic.rs", "div_rem_native")
def div_rem_native(m):
    n, d = m.unsigned("n d", U128)
    high, low = words(m, n, "(n >> 64) as u64, and n as u64 keeps the low word")
    m.guard(d <= U64 - 1, "d <= u64::MAX")
    m.guard(d > 0, "a zero divisor aborts at the first native division")
    m.fits(d, U64, "d as u64")
    upper, rest = m.divide(high, d)
    m.holds(rest < d, "div_rem_u64 gets a high word below the divisor")
    m.fits(rest * U64, U128, "u128::from(rest) << 64, and low fills the empty low word")
    lower, remainder = divided(m, rest * U64 + low, d, "div_rem_u64, proved above", U64)
    m.fits(upper * U64, U128, "u128::from(upper) << 64, and lower fills the empty low word")
    m.holds((upper * U64 + lower) * d + remainder == n, "quotient and remainder are exact")
    per_shift(m, LOG_SHIFTS, wide_divisor)


def wide_divisor(m, shift):
    """`div_rem_native` for a divisor above u64::MAX, with leading_zeros() == shift."""
    power = 2**shift
    n, d = m.unsigned("n d", U128)
    m.guard(d >= U64, "d <= u64::MAX takes the other branch")
    m.fact(And(2**127 <= d * power, d * power < U128), f"leading_zeros() == {shift}")
    m.fits(d * power, U128, "d << shift keeps every bit")
    high, low = words(m, n, "(n >> 64) as u64, and n as u64 keeps the low word")
    top, _ = m.divide(n, IntVal(2 ** (64 - shift)))
    _, kept = m.divide(low, IntVal(2 ** (64 - shift)))
    m.fits(kept * power, U64, "low << shift")
    m.holds(top * U64 + kept * power == n * power, "low << shift drops only the bits that n >> (64 - shift) holds")
    m.holds(And(top < d * power, d * power >= 2**127), "div_rem_digit gets rest below a divisor with its top bit set")
    quotient, remainder = divided(m, top * U64 + kept * power, d * power, "div_rem_digit, proved above", U64)
    m.holds(remainder == power * (n - quotient * d), "the normalized remainder has `shift` zero bits")
    m.holds(And(n - quotient * d >= 0, n - quotient * d < d), "remainder >> shift is exact")


@proof("math/arithmetic.rs", "full_product")
def full_product(m):
    lhs, rhs = m.unsigned("lhs rhs", U128)
    a1, a0 = words(m, lhs, "(lhs >> 64) as u64, and lhs as u64 keeps the low word")
    b1, b0 = words(m, rhs, "(rhs >> 64) as u64, and rhs as u64 keeps the low word")
    # widening_mul_u64 is exact (Dusk.wideningMul_eq).
    low_low, low_high, high_low, high_high = a0 * b0, a0 * b1, a1 * b0, a1 * b1
    ll1, ll0 = m.divide(low_low, IntVal(U64))
    lh1, lh0 = m.divide(low_high, IntVal(U64))
    hl1, hl0 = m.divide(high_low, IntVal(U64))
    middle = ll1 + lh0 + hl0
    m.fits(middle, 3 * U64, "the middle sum is below 3 * 2^64")
    carry, kept = m.divide(middle, IntVal(U64))
    low = ll0 + kept * U64
    m.fits(low, U128, "middle << 64 keeps its low word, and the carry goes to `high`")
    high = high_high + lh1 + hl1 + carry
    m.fits(high, U128, "the high half")
    m.holds(high * U128 + low == lhs * rhs, "the halves are the exact product")


@proof("math/arithmetic.rs", "div_rem_wide")
def div_rem_wide(m):
    high, low, divisor = m.unsigned("high low divisor", U128)
    m.fact(high < divisor, "the one caller, mul_div_rem_u128, requires high < denominator")
    low_high, low_low = words(m, low, "(low >> 64) as u64, and low as u64 keeps the low word")
    m.guard(divisor <= U64 - 1, "divisor <= u64::MAX")
    m.fits(divisor, U64, "divisor as u64")
    m.fits(high, U64, "high as u64")
    m.fits(high * U64 + low_high, U128, "join: upper << 64, and lower fills the empty low word")
    m.holds(high < divisor, "the first div_rem_u64 gets a high word below the divisor")
    upper, rest = divided(m, high * U64 + low_high, divisor, "div_rem_u64, proved above", U64)
    m.holds(rest < divisor, "the second div_rem_u64 gets a high word below the divisor")
    lower, remainder = divided(m, rest * U64 + low_low, divisor, "div_rem_u64, proved above", U64)
    m.fits(upper * U64 + lower, U128, "join(upper, lower)")
    m.holds((upper * U64 + lower) * divisor + remainder == high * U128 + low, "quotient and remainder are exact")
    per_shift(m, LOG_SHIFTS, wide_long_division)


def wide_long_division(m, shift):
    """`div_rem_wide` for a divisor above u64::MAX, with leading_zeros() == shift."""
    power = 2**shift
    high, low, divisor = m.unsigned("high low divisor", U128)
    m.guard(divisor >= U64, "divisor <= u64::MAX takes the other branch")
    m.fact(high < divisor, "the one caller, mul_div_rem_u128, requires high < denominator")
    m.fact(And(2**127 <= divisor * power, divisor * power < U128), f"leading_zeros() == {shift}")
    scaled = divisor * power
    m.fits(scaled, U128, "divisor << shift keeps every bit")
    m.fits(high * power, U128, "high << shift keeps every bit")
    top, bottom = m.divide(low, IntVal(2 ** (128 - shift)))
    m.holds(top < power, "low >> (128 - shift) fills only the bits the shift emptied")
    upper_word, lower_word = high * power + top, bottom * power
    m.fits(lower_word, U128, "low << shift")
    m.holds(upper_word * U128 + lower_word == (high * U128 + low) * power, "low << shift drops only the bits `high` took")
    middle, last = words(m, lower_word, "(low >> 64) as u64, and low as u64 keeps the low word")
    m.holds(And(upper_word < scaled, scaled >= 2**127), "the first div_rem_digit gets rest below a top-bit divisor")
    upper, rest = divided(m, upper_word * U64 + middle, scaled, "div_rem_digit, proved above", U64)
    m.holds(rest < scaled, "the second div_rem_digit gets rest below the divisor")
    lower, remainder = divided(m, rest * U64 + last, scaled, "div_rem_digit, proved above", U64)
    m.fits(upper * U64 + lower, U128, "join(upper, lower)")
    quotient, dividend = upper * U64 + lower, high * U128 + low
    m.holds(remainder == power * (dividend - quotient * divisor), "the normalized remainder has `shift` zero bits")
    m.holds(And(dividend - quotient * divisor >= 0, dividend - quotient * divisor < divisor), "remainder >> shift is exact")


@proof("math/arithmetic.rs", "mul_div_rem_u128")
def mul_div_rem_u128(m):
    value, numerator, denominator = m.unsigned("value numerator denominator", U128)
    m.guard(denominator > 0, "require!(denominator > 0)")
    narrow = And(value <= U64 - 1, numerator <= U64 - 1)
    m.fits(If(narrow, value, 0), U64, "value as u64")
    m.fits(If(narrow, numerator, 0), U64, "numerator as u64")
    high, low = m.unsigned("high low", U128)
    m.fact(high * U128 + low == value * numerator, "full_product, proved above")
    m.guard(Or(narrow, high == 0, high < denominator), "require!(high < denominator)")
    m.holds(Implies(Not(Or(narrow, high == 0)), high < denominator), "div_rem_wide gets high < denominator")
    quotient, _ = divided(m, high * U128 + low, denominator, "div_rem_wide or div_rem_native, proved above")
    m.fits(quotient, U128, "the quotient fits u128 exactly when high < denominator")


@proof("math/arithmetic.rs", "ratio_lte_full_width")
def ratio_lte_full_width(m):
    a, b, c, d = m.unsigned("left_numerator left_denominator right_numerator right_denominator", U128)
    narrow = And(a <= U64 - 1, b <= U64 - 1, c <= U64 - 1, d <= U64 - 1)
    for name, value in (("left_numerator", a), ("left_denominator", b), ("right_numerator", c), ("right_denominator", d)):
        m.fits(If(narrow, value, 0), U64, f"{name} as u64 under narrow()")
    h1, l1, h2, l2 = m.unsigned("h1 l1 h2 l2", U128)
    m.fact(And(h1 * U128 + l1 == a * d, h2 * U128 + l2 == c * b), "full_product, proved above")
    ordered = Or(h1 < h2, And(h1 == h2, l1 <= l2))
    m.holds(ordered == (a * d <= c * b), "the (high, low) halves order like the products")


@proof("math/arithmetic.rs", "checked_product")
def checked_product(m):
    lhs, rhs = m.unsigned("lhs rhs", U128)
    small = And(lhs <= U32 - 1, rhs <= U32 - 1)
    word = And(lhs <= U64 - 1, rhs <= U64 - 1)
    for name, value in (("lhs", lhs), ("rhs", rhs)):
        m.fits(If(word, value, 0), U64, f"{name} as u64 in the two narrow branches")
    m.fits(If(small, lhs * rhs, 0), U64, "two 32-bit factors: the u64 product does not wrap")


@proof("math/borrow_controller.rs", "evolve")
def evolve(m):
    elapsed, half_life = m.unsigned("elapsed half_life", U64)
    m.fact(half_life > 0, "configured half-lives are positive")
    whole, _ = m.divide(elapsed, half_life)
    m.guard(whole < 128, "require!(whole < 128)")
    # A shift amount below the width keeps 1 << whole exact.
    m.holds(And(whole >= 0, whole <= 127), "1 << whole stays inside 128 bits")


@proof("math/borrow_controller.rs", "half_life_crossing_ms")
def half_life_crossing_ms(m):
    high, low = BitVec("high", 128), BitVec("low", 128)
    high_bits, low_bits = BitVec("high_bits", 128), BitVec("low_bits", 128)
    m.guard(And(low != 0, UGE(high, low)), "require!(low > 0 && high >= low)")
    m.fact(And(ULT(high_bits, 128), LShR(high, high_bits) == 1), "ilog2 of high")
    m.fact(And(ULT(low_bits, 128), LShR(low, low_bits) == 1), "ilog2 of low")
    m.holds(UGE(high_bits, low_bits), "the difference of the logarithms is not negative")
    first = high_bits - low_bits
    short = ULT(LShR(high, first), low)
    m.holds(Implies(short, UGE(first, 1)), "whole -= 1 does not underflow")
    whole = If(short, first - 1, first)
    m.holds(LShR(low << whole, whole) == low, "low << whole keeps every bit")
    m.holds(ULE(low << whole, high), "low << whole is at most high")
    m.holds(Or(whole == 127, ULT(LShR(high, whole + 1), low)), "whole is the largest such shift")
    # The remaining shifts: 32 fractional bits, the interval in the same units, then a product
    # with the half-life.
    n = Machine()
    count, fraction, half_life = n.unsigned("count", 128), n.unsigned("fraction", U32), n.unsigned("half_life", U64)
    n.fits(count * U32, U128, "(whole as u128) << 32")
    bit = n.unsigned("bit", 32)
    n.holds(bit < 128, "1_u128 << bit for a bit in 0..32")
    n.fits((count * U32 + fraction) * half_life, U128, "the crossing time before its shift")
    slots, elapsed = n.unsigned("slots elapsed", U64)
    n.fact(elapsed == slots * constant("TARGET_MS_PER_SLOT"), "the callers' elapsed_ms is slots_to_ms(..), checked")
    n.fits((elapsed + 1) * U32, U128, "(u128::from(elapsed_ms) + 1) << 32")
    # A crossing after the interval is reported as elapsed_ms + 1. A whole number of slots is an
    # even number of milliseconds, never u64::MAX, so the addition never saturates.
    n.fits(elapsed + 1, U64, "elapsed_ms.saturating_add(1) is elapsed_ms + 1")
    n.consistent()
    m.claims += n.claims


@proof("math/price.rs", "scaled_quotient")
def scaled_quotient(m):
    numerator, scale = m.unsigned("numerator scale", U128)
    m.guard(numerator < U64, "numerator <= u64::MAX")
    m.guard(scale < U64, "SCALE <= u64::MAX")
    m.fits(numerator, U64, "numerator as u64")
    m.fits(scale, U64, "SCALE as u64")


def decay_exponent(m):
    elapsed, half_life = m.unsigned("elapsed half_life", U64)
    m.guard(half_life > 0, "half_life_ms == 0 returns")
    scaled = elapsed * constant("NATURAL_LOG_OF_TWO_NAD")
    m.fits(scaled, U128, "the product never saturates")
    exponent, _ = m.divide(scaled, half_life)
    bounded_minimum(m, exponent, 2**63 - 1, 2**63, "the exponent as i64")


@proof("math/risk.rs", "ema_decay_nad")
def ema_decay_nad(m):
    decay_exponent(m)


@proof("math/risk.rs", "price_ema")
def price_ema(m):
    value, observed = m.unsigned("value observed", U128)
    remainder = m.signed("remainder", 32)
    alpha = m.unsigned("alpha", U64)
    m.guard(And(value > 0, observed > 0), "value == 0 || observed == 0 returns")
    m.guard(alpha < NAD, "alpha_nad >= NAD returns")
    m.fact(
        And(-NAD // 2 <= remainder, remainder < NAD // 2),
        "a stored remainder is 0 or one this function returned: amm/mod.rs writes only these, and "
        "cap_at_trade_start keeps a stored pair or writes (start, 0)",
    )
    weight = NAD - alpha
    distance = If(value > observed, value - observed, observed - value)
    units, sub_unit = m.divide(distance, IntVal(NAD))
    moved = units * weight
    m.holds(moved <= units * NAD, "moved is at most the whole part of the distance")
    m.fits(moved, U128, "units * weight")
    m.fits_signed(sub_unit, 64, "sub_unit as i64")
    m.fits_signed(weight, 64, "weight as i64")
    m.fits_signed(alpha, 64, "alpha_nad as i64")
    toward = sub_unit * weight
    m.holds(And(toward >= 0, toward <= sub_unit * NAD), "the partial step is at most the partial distance")
    m.fits_signed(toward, 64, "(sub_unit as i64).wrapping_mul(weight as i64) does not wrap")
    m.fits_signed(IntVal(NAD), 64, "NAD as i64")
    # The remainder's product does not wrap for any i32, stored range or not.
    n = Machine()
    any_remainder, any_alpha = n.signed("any_remainder", 32), n.unsigned("any_alpha", NAD)
    n.fits_signed(any_remainder * any_alpha, 64, "i64::from(remainder).wrapping_mul(alpha_nad as i64) does not wrap")
    n.consistent()
    m.claims += n.claims
    weighted = remainder * alpha
    m.holds(And(weighted <= NAD * (NAD // 2), weighted >= -NAD * (NAD // 2)), "the weighted remainder is small")
    # The nearest billionth of |weighted|, ties away from zero, with the sign put back.
    magnitude = If(weighted >= 0, weighted, -weighted)
    m.fits(magnitude + NAD // 2, U64, "unsigned_abs() + NAD / 2")
    kept, _ = m.divide(magnitude + NAD // 2, IntVal(NAD))
    m.fits_signed(kept, 64, "(..) / NAD as i64")
    retained = If(weighted > 0, kept, If(weighted < 0, -kept, 0))
    m.holds(And(retained <= NAD // 2, retained >= -(NAD // 2)), "the retained part is at most half a unit")
    billionths = If(observed > value, toward, -toward) + retained
    m.fits_signed(billionths, 64, "billionths")
    m.fits_signed(billionths + NAD // 2, 64, "billionths + scale / 2")
    whole, next_remainder = Int("whole"), billionths + NAD // 2 - Int("whole") * NAD - NAD // 2
    m.fact(And(whole * NAD <= billionths + NAD // 2, billionths + NAD // 2 < (whole + 1) * NAD), "div_floor_ceil_i64(..).0 is the floor")
    m.fits_signed(whole, 64, "the floor as i64")
    m.fits_signed(whole * NAD, 64, "whole * scale")
    m.holds(And(-NAD // 2 <= next_remainder, next_remainder < NAD // 2), "the next remainder is in range")
    m.fits_signed(next_remainder, 32, "next_remainder as i32")
    base = If(observed > value, value + moved, value - moved)
    m.fits(base, U128, "value moved by whole units")
    m.holds(Implies(observed > value, whole <= sub_unit + 1), "a partial step up is at most the partial distance")
    m.fits(If(whole >= 0, whole, 0), U128, "whole as u128 when it is not negative")
    m.fits(base + whole, U128, "the next value")


@proof("math/op_gamm/interval.rs", "sqrt_q56")
def sqrt_q56(m):
    value = m.signed("value", 128)
    m.guard(value >= 0, "require!(value >= 0)")
    m.fits(value, U128, "value as u128, on both paths")
    m.guard(value != 0, "value == 0 returns")
    # Narrow path: `isqrt` of n = value * 2^56, with no shift or cast here.
    # Wide path: n is below 2^183, and `shift` is even and brings it down to 128 bits.
    m.fits(value * ONE_Q56, 2**183, "U256::from(value) << 56")
    wide_bits = m.unsigned("wide_bits", 184)
    half, _ = m.divide(If(wide_bits > 128, wide_bits - 128, 0) + 1, IntVal(2))
    m.holds(half <= 28, "half the shift is at most 28")
    root = m.unsigned("root", U64)
    m.fact(root < U64, "isqrt of a u128 is below 2^64")
    m.fits((root + 1) * 2**28, 2**256, "the wide seed")


@proof("math/op_gamm/interval.rs", "sqrt")
def interval_sqrt(m):
    lo, hi, root = m.signed("lo hi root", 128)
    m.guard(lo >= 0, "sqrt_q56(self.lo) rejects a negative end")
    m.fact(lo <= hi, "intervals are ordered: every constructor in Interval.Basic keeps lo <= hi")
    m.fits(hi, U128, "self.hi as u128, on both paths")
    m.fits(hi * ONE_Q56, 2**256, "U256::from(self.hi) << 56")
    m.guard(root > 0, "lower > 0")
    m.fits(root, U128, "lower as u128")
    m.fits(If(root <= U64 - 1, root, 0), U64, "l as u64 under l <= u64::MAX")
    m.fact(root * root <= lo * ONE_Q56, "sqrt_q56 rounds down (Lean sqrtQ56)")
    m.holds(root * root <= hi * ONE_Q56, "the residual is not negative")


@proof("math/op_gamm/interval.rs", "divide_integer")
def divide_integer(m):
    lo, hi, n = m.signed("lo hi n", 128)
    m.guard(n > 0, "require!(n > 0)")
    m.guard(lo >= -(2**63), "self.lo >= i64::MIN")
    m.guard(hi <= 2**63 - 1, "self.hi <= i64::MAX")
    m.guard(n <= 2**63 - 1, "n <= i64::MAX")
    m.fact(lo <= hi, "intervals are ordered")
    m.fits(n, U64, "n as u64")
    for name, value in (("lo", lo), ("hi", hi)):
        m.fits_signed(value, 64, f"self.{name} as i64")
    # div_floor_ceil_i64 returns i128, so its quotients need no cast.


@proof("math/op_gamm/interval.rs", "mul")
def interval_mul(m):
    a_lo, a_hi, b_lo, b_hi = m.signed("a_lo a_hi b_lo b_hi", 128)
    m.fact(And(a_lo <= a_hi, b_lo <= b_hi), "intervals are ordered: every constructor in Interval.Basic keeps lo <= hi")
    m.guard(And(a_lo >= 0, b_lo >= 0), "self.lo >= 0 && other.lo >= 0")
    m.guard(And(a_hi <= U64 - 1, b_hi <= U64 - 1), "self.hi <= u64::MAX && other.hi <= u64::MAX")
    for name, value in (("self.lo", a_lo), ("other.lo", b_lo), ("self.hi", a_hi), ("other.hi", b_hi)):
        m.fits(value, U64, f"{name} as u64")
    # widening_mul_u64 is exact (Dusk.wideningMul_eq).
    lo, _ = m.divide(a_lo * b_lo, IntVal(ONE_Q56))
    m.fits_signed(lo, 128, "lo as i128")
    whole, rest = m.divide(a_hi * b_hi, IntVal(ONE_Q56))
    m.fits_signed(whole + If(rest != 0, 1, 0), 128, "the rounded-up hi as i128")


@proof("math/op_gamm/interval.rs", "ln_point")
def ln_point(m):
    leading = m.unsigned("leading", 129)
    m.fact(And(leading >= 1, leading <= 127), "leading zeros of a positive i128")
    m.guard(And(leading >= 1, leading <= 127), "require!(value > 0)")
    power = 127 - leading - 56
    m.fits_signed(leading, 32, "leading_zeros() as i32")
    m.holds(And(power <= 70, -power <= 56), "both shifts of 1_i128 stay below the sign bit")
    z_lo, z_hi = m.signed("z_lo z_hi", 128)
    m.guard(And(z_lo >= 0, z_hi < ONE_Q56 // 2), "require!(z.lo >= 0 && z.hi < ONE / 2)")
    m.fact(z_lo <= z_hi, "intervals are ordered")
    m.fits(z_lo, U64, "z.lo as u64")
    square, _ = m.divide(z_lo * z_lo, IntVal(ONE_Q56))
    m.holds(square < ONE_Q56 // 4, "the square is below a quarter")
    m.fits(square, U64, "(term * term >> 56) as u64")
    term, k = m.unsigned("term k", U64)
    m.fact(term < ONE_Q56 // 2, "induction: a term is below one half")
    m.fact(k < 24, "the loop bound")
    m.fits(2 * k + 1, 2**31, "(2 * k + 1) as u64")
    following, _ = m.divide(term * square, IntVal(ONE_Q56))
    m.holds(following < ONE_Q56 // 2, "the next term is below one half")
    m.fits(following, U64, "(term * square >> 56) as u64")


@proof("math/op_gamm/interval.rs", "exp_point")
def exp_point(m):
    value, reduced_lo, reduced_hi = m.signed("value reduced_lo reduced_hi", 128)
    m.guard(value > 0, "zero and negative values return earlier")
    power, _ = m.divide(value, IntVal(LN2_Q56 + 1))
    m.guard(power <= 60, "require!(power <= 60)")
    m.holds(And(power >= 0, power < 127), "1_i128 << power stays below the sign bit")
    m.guard(And(reduced_lo >= 0, reduced_hi < 7 * ONE_Q56 / 10), "require!(reduced.lo >= 0 && reduced.hi < 0.7)")
    m.fact(reduced_lo <= reduced_hi, "intervals are ordered")
    m.fits(reduced_lo, U64, "reduced.lo as u64")
    m.fits(IntVal(ONE_Q56), U64, "ONE as u64")
    term, k = m.unsigned("term k", U64)
    m.fact(term <= ONE_Q56, "induction: a term is at most one")
    m.fact(And(k >= 1, k <= 24), "the loop bound")
    m.fits(k, U64, "k as u64")
    product, _ = m.divide(term * reduced_lo, IntVal(ONE_Q56))
    m.holds(product <= ONE_Q56, "the product is at most one")
    m.fits(product, U64, "(term * reduced >> 56) as u64")
    following, _ = m.divide(product, k)
    m.holds(following <= ONE_Q56, "the next term is at most one")


# --- math/op_gamm.rs -----------------------------------------------------------------------------


def nonnegative_price(m, prefix="price"):
    """Ends of a price interval. A price is an exponential times a nonnegative ratio, and every end
    of either is a rounded quotient of nonnegative numbers."""
    a, b = m.unsigned(f"{prefix}_a {prefix}_b", 2**127)
    d = m.unsigned(f"{prefix}_d", 2**127)
    m.fact(d > 0, "rounded_ratio rejects a zero denominator")
    lo, _ = m.divide(a * b, d)
    m.holds(lo >= 0, "a rounded quotient of nonnegative numbers is not negative")
    hi = m.signed(f"{prefix}_hi", 128)
    m.fact(lo < 2**127, "narrow() rejects an i128 overflow")
    m.fact(lo <= hi, "intervals are ordered")
    return lo, hi


@proof("math/op_gamm.rs", "historical_mark_nad")
def historical_mark_nad(m):
    lo, hi = nonnegative_price(m)
    half, _ = m.divide(hi - lo, IntVal(2))
    m.fits(lo + half, U128, "middle as u128")


@proof("math/op_gamm.rs", "price_bounds_e18")
def price_bounds_e18(m):
    lo, hi = m.signed("lo hi", 128)
    m.guard(lo > 0, "require!(p.lo > 0)")
    m.fact(lo <= hi, "intervals are ordered")
    m.fits(lo, U128, "p.lo as u128")
    m.fits(hi, U128, "p.hi as u128")


def clamped_at_zero(m, *names):
    for name in names:
        value = m.signed(name, 128)
        m.fits(maximum(value, 0), U128, f"{name}.max(0) as u128")


@proof("math/op_gamm.rs", "invariant_point_at_price_e18")
def invariant_point_at_price_e18(m):
    clamped_at_zero(m, "growth", "ratio")


@proof("math/op_gamm.rs", "native_seed")
def native_seed(m):
    clamped_at_zero(m, "output_fraction")


@proof("math/op_gamm.rs", "solve_output")
def solve_output(m):
    clamped_at_zero(m, "factor", "per_input", "flattening")
    lo, hi = nonnegative_price(m, "endpoint")
    m.fits(hi, U128, "endpoint_price.hi as u128")
    m.fits(lo, U128, "endpoint_price.lo as u128")
    delta_lo, delta_hi, step = m.signed("delta_lo delta_hi step", 128)
    m.fact(delta_lo <= delta_hi, "intervals are ordered")
    m.fact(delta_hi - delta_lo < 2**127, "the subtraction is checked")
    m.fits(delta_hi - delta_lo, U128, "(delta.hi - delta.lo) as u128")
    m.fact(step > -(2**127), "checked_abs() and abs_max() reject i128::MIN")
    m.fits(If(step >= 0, step, -step), U128, "adjusted as u128")


@proof("math/op_gamm.rs", "integral_cached")
def integral_cached(m):
    depth = m.unsigned("depth", 256)
    m.guard(depth <= 24, "require!(depth <= 24)")
    m.holds(And(depth >= 0, depth < 127), "1_i128 << depth stays below the sign bit")


# --- retirement/mod.rs ---------------------------------------------------------------------------

OWNER_COUNT = int(re.search(r"OWNERS: \[Pubkey; (\d+)\]", (SOURCE / "retirement/scope.rs").read_text())[1])


def owner_bit(m):
    index = m.unsigned("index", 256)
    m.guard(index < OWNER_COUNT, "checked_owner rejects index >= OWNERS.len()")
    m.holds(And(index >= 0, index < 8), "1 << index stays inside the u8 mask")


@proof("retirement/mod.rs", "-")
def all_owners(m):
    m.fits(IntVal(2**OWNER_COUNT - 1), 2**8, "ALL_OWNERS as u8")


@proof("retirement/mod.rs", "handle_clear")
def handle_clear(m):
    owner_bit(m)
    length = m.unsigned("length", U64)
    m.fact(length <= 10 * 1024 * 1024, "the runtime caps account data at 10 MiB")
    m.fits(length, U32, "data.len() as u32")


@proof("retirement/mod.rs", "minimum_net")
def minimum_net(m):
    quote = m.unsigned("quote", U64)
    net = Int("net")
    m.fact(And((net - 1) * 10_000 < quote * 9_900, quote * 9_900 <= net * 10_000), "div_ceil")
    m.holds(And(net >= 0, net <= quote), "a rounded-up 99% is at most the whole")
    m.fits(net, U64, "the net amount as u64")


@proof("retirement/mod.rs", "handle_pay")
def handle_pay(m):
    owner_bit(m)


@proof("retirement/mod.rs", "verify_owner_evidence")
def verify_owner_evidence(m):
    depth, length = m.unsigned("depth length", U64)
    m.guard(length == 3, "the proof length must be ilog2(OWNERS.len().next_power_of_two())")
    m.fact(depth < length, "enumerate()")
    m.holds(depth < 64, "1 << depth stays inside usize")


# --- state ---------------------------------------------------------------------------------------


def distress_progress(m):
    collateral, debt = m.unsigned("collateral debt", U64)
    maintenance = m.unsigned("maintenance", U16)
    m.guard(debt > 0, "debt == 0 returns")
    m.guard(debt < collateral, "debt >= collateral_value returns")
    m.guard(And(maintenance > 0, maintenance < BPS), "validate(): maintenance is within (0, 100%)")
    required = collateral * maintenance
    equity = (collateral - debt) * BPS
    m.fits(required, U128, "required")
    m.fits(equity, U128, "equity")
    missing = If(required > equity, required - equity, 0)
    m.fits(missing * BPS, U128, "the scaled shortfall")
    m.holds(required > 0, "the required equity is positive")
    progress, _ = m.divide(missing * BPS, required)
    m.holds(progress <= BPS, "progress is at most the whole")
    return progress


@proof("state/borrow_position.rs", "distress_progress_bps")
def distress_progress_bps(m):
    m.fits(distress_progress(m), U16, "progress as u16")


@proof("state/borrow_position.rs", "rates")
def rates(m):
    progress = m.unsigned("progress", U16)
    m.fact(progress <= BPS, "distress_progress_bps, proved above")
    discount, _ = m.divide(450 * progress, IntVal(BPS))
    reward, _ = m.divide(100 * progress, IntVal(BPS))
    m.fits(450 * progress, U64, "450 * progress")
    m.fits(discount, U16, "the discount as u16")
    least = constant("LIQUIDATION_MINIMUM_DISCOUNT_BPS", "state/borrow_position.rs")
    m.fits(least + discount, U16, "minimum + discount")
    m.fits(reward, U16, "the reward as u16")


@proof("state/borrow_position.rs", "liquidation_fee")
def liquidation_fee(m):
    fee = m.unsigned("fee", U128)
    surplus = m.unsigned("surplus", U64)
    bounded_minimum(m, fee, surplus, U64, "fee.min(surplus_cap) as u64")


@proof("state/leverage_position.rs", "release_opening_basis")
def release_opening_basis(m):
    whole, fraction, held, before = m.unsigned("whole fraction held before", U64)
    m.guard(before > 0, "before == 0 returns")
    m.fact(held <= before, "every caller passes the collateral before a checked debit")
    basis = whole * U64 + fraction
    m.fits(whole * U64, U128, "whole << 64")
    m.fits(basis, U128, "whole << 64 | fraction")
    remaining, _ = m.divide(basis * held, before)
    m.holds(remaining <= basis, "the basis only falls")
    high, low = m.divide(remaining, IntVal(U64))
    m.fits(high, U64, "(remaining >> 64) as u64")
    m.holds(high * U64 + low == remaining, "the two stored words are the whole value")


@proof("state/operator.rs", "candidate")
def candidate(m):
    start, target = m.unsigned("start target", U64)
    elapsed, duration = m.unsigned("elapsed duration", U64)
    m.guard(elapsed < duration, "slot >= end_slot returns")
    m.guard(elapsed > 0, "slot <= start_slot returns")
    distance = If(target >= start, target - start, start - target)
    m.fits(distance * elapsed, U128, "distance * elapsed")
    step, _ = m.divide(distance * elapsed, duration)
    m.holds(step <= distance, "a step is at most the distance")
    m.fits(step, U64, "the step as u64")
    value = If(target >= start, start + step, start - step)
    m.holds(And(value >= minimum(start, target), value <= maximum(start, target)), "between the two curves")
    m.fits(value, U64, "the interpolated value")
    m.fact(And(start < U16, target < U16), "widths are u16")
    m.fits(maximum(value, 1), U16, "a width as u16")
    # The cap at these widths.
    core, outer = m.unsigned("core outer", U64)
    m.fact(And(core >= NAD, outer >= NAD), "a square root of one plus a width is at least one")
    inner, _ = m.divide(IntVal(NAD * NAD), core)
    second, _ = m.divide(IntVal(NAD * NAD), outer)
    both, _ = m.divide(inner + second, IntVal(2))
    m.holds(And(inner <= NAD, both <= NAD), "an inverse width is at most one")
    share = NAD - constant("MIN_AMM_TAIL_SHARE_NAD", "state/market.rs")
    used, _ = m.divide(share * maximum(inner, both), IntVal(NAD))
    m.holds(NAD - used >= NAD - share, "the inverse amplification is at least the tail floor")
    cap, _ = m.divide(IntVal(NAD * NAD), NAD - used)
    m.fits(cap, U64, "maximum_amplification as u64")


@proof("state/referral_partner.rs", "with_protocol_revenue_and_carry")
def referral(m):
    earned_q64 = m.unsigned("earned_q64", U128)
    whole_atoms, units = m.unsigned("whole_atoms units", U128)
    revenue = m.unsigned("revenue", U64)
    share = m.unsigned("share", U16)
    m.guard(share <= BPS, "validate_interest_share_bps")
    scale = BPS * U64
    m.fits(IntVal(scale), U128, "bps << 64")
    m.fact(units < scale, "the stored fraction is one this function returned")
    high, low = m.divide(earned_q64, IntVal(U64))
    m.fits(low, U64, "earned as u64 keeps the low word, and >> 64 uses the high one")
    m.fits(high * share, U128, "whole_bps")
    whole, rest = m.divide(high * share, IntVal(BPS))
    m.fits(rest * U64, U128, "(whole_bps % bps) << 64")
    fraction = rest * U64 + low * share + units
    m.fits(fraction, U128, "the sum of the fractions")
    extra, kept = m.divide(fraction, IntVal(scale))
    earned = whole + extra
    m.fits(earned, U128, "earned")
    m.holds(earned * scale + kept == earned_q64 * share + units, "nothing earned is lost or invented")
    available = whole_atoms + earned
    m.guard(available < U128, "checked_add")
    paid = minimum(available, revenue)
    m.fits(paid, U64, "the referral amount as u64")
    m.fits(available - paid, U128, "the unfunded rest")


# --- transitions/amm -----------------------------------------------------------------------------


@proof("transitions/amm/curve.rs", "shifted_low_u128")
def shifted_low_u128(m):
    w0, w1, w2 = (BitVec(name, 64) for name in ("w0", "w1", "w2"))
    bit = BitVec("bit", 192)
    m.fact(And(UGT(bit, 0), ULT(bit, 64)), "shift % 64, and zero takes the other branch")
    value = Concat(w2, w1, w0)
    low = Concat(w1, w0)
    amount = Extract(127, 0, bit)
    result = LShR(low, amount) | (Concat(BitVecVal(0, 64), w2) << (128 - amount))
    m.holds(result == Extract(127, 0, LShR(value, bit)), "the result is the low 128 bits of value >> shift")


@proof("transitions/amm/curve.rs", "approximate_quotient")
def approximate_quotient(m):
    # The quotient of two u128 values, shifted inside 512 bits. 640 bits hold any lost ones.
    quotient, bits, shift = BitVec("quotient", 128), BitVec("bits", 640), BitVec("shift", 640)
    wide = Concat(BitVecVal(0, 512), quotient)
    m.fact(And(ULE(bits, 128), LShR(wide, bits) == 0), "bits() counts up to the top bit")
    m.fact(ULE(shift, 512), "a shift is at most 512 - 127")
    m.guard(ULE(bits + shift, 512), "quotient.bits() + shift <= 512")
    m.holds(LShR(wide << shift, 512) == 0, "quotient << shift keeps every bit")


@proof("transitions/amm/curve.rs", "confirmed_quadratic_root")
def confirmed_quadratic_root(m):
    bits = m.unsigned("bits", 513)
    half, _ = m.divide(If(bits > 128, bits - 128, 0) + 1, IntVal(2))
    m.holds(half <= 192, "half the shift is at most 192")
    m.fits(IntVal(U64 * 2**192), 2**512, "isqrt << (shift / 2) keeps every bit")


@proof("transitions/amm/fees.rs", "uncapped_divergence_state_potential_raw_saturating")
def divergence_potential(m):
    outward, center = m.unsigned("outward center", U64)
    m.guard(outward > 0, "outward == 0 returns")
    m.guard(center > 0, "require!(center > 0)")
    endpoint = center + outward
    m.guard(endpoint < U64, "checked_add on u64")
    m.fits(outward * outward, U128, "outward^2")
    first, first_rest = m.divide(outward * outward, center)
    _, share_rest = m.divide(first, endpoint)
    m.fits(share_rest * outward, U128, "the remainder product")
    _, second_rest = m.divide(share_rest * outward, endpoint)
    m.fits(second_rest * U64, U128, "second_remainder << 64")
    m.fits(first_rest * U64, U128, "first_remainder << 64")
    a, _ = m.divide(second_rest * U64, endpoint)
    b, _ = m.divide(first_rest * U64, center)
    m.holds(And(a < U64, b < U64), "both fractions are below one")
    m.fits(b * outward, U128, "the carried fraction")
    c, _ = m.divide(b * outward, endpoint)
    m.holds(c < U64, "the carried fraction is below one")
    m.holds(a + c < 2 * U64, "one conditional carry is enough")


@proof("transitions/amm/fees.rs", "uncapped_divergence_marginal_rate_raw_nad")
def divergence_rate(m):
    outward = m.unsigned("outward", U64)
    m.fits(outward * 2**48, U128, "outward << 48, for a u64 coordinate")
    m.fits(IntVal(2**48), U128, "q48 = 1 << 48")
    bounded_minimum(m, m.unsigned("rate", U128), U64 - 1, U64, "rate as u64")


@proof("transitions/amm/fees.rs", "capped_divergence_outward_raw")
def capped_divergence_outward(m):
    q48 = 2**48
    fraction = m.unsigned("fraction", q48)
    m.fact(fraction >= 1, "the search tries only midpoints strictly between 0 and 2^48")
    squared, _ = m.divide(fraction * fraction, IntVal(q48))
    m.fits(squared, U64, "(fraction^2 >> 48) as u64")
    numerator = squared * (3 * q48 - fraction)
    m.holds(numerator < 2**98, "the shape numerator is below 2^98")
    limit = m.unsigned("shape_limit", U128)
    m.guard(limit > U64 - 1, "u64::try_from(shape_limit) failed")
    exact = limit * (q48 - fraction)
    saturated = minimum(exact, U128 - 1)
    m.holds((numerator < saturated) == (numerator < exact), "a saturated limit compares the same")
    outward, center = m.unsigned("outward", U128), m.unsigned("center", U64)
    most = U64 - 1 - center
    m.holds(
        minimum(minimum(outward, U64 - 1), most) == minimum(outward, most),
        "the one caller takes .min(u64::MAX - center), so u64::MAX in place of a wider outward changes nothing",
    )


@proof("transitions/amm/fees.rs", "decay_volatility_nad")
def decay_volatility(m):
    decay_exponent(m)


@proof("transitions/amm/fees.rs", "volatility_after_success_nad")
def volatility_after_success(m):
    bounded_minimum(m, m.unsigned("move", U128), m.unsigned("shock_cap", U64), U64, "capped_shock as u64")


@proof("transitions/amm/mod.rs", "from_inventory")
def from_inventory(m):
    base_net, quote_net, base, quote = m.signed("base_net quote_net base quote", 128)
    m.guard(base_net >= 0, "base_opposite_net >= 0")
    m.guard(quote_net >= 0, "quote_opposite_net >= 0")
    m.guard(base > 0, "require!(ordinary_base > 0)")
    m.guard(quote > 0, "require!(ordinary_quote > 0)")
    for name, value in (("base_net", base_net), ("quote_net", quote_net), ("base", base), ("quote", quote)):
        m.fits(value, U128, f"{name} as u128")


@proof("transitions/amm/mod.rs", "frozen_adjusted_inventory")
def frozen_adjusted_inventory(m):
    base, quote = m.signed("base quote", 128)
    m.guard(base > 0, "require!(base > 0)")
    m.guard(quote > 0, "require!(quote > 0)")
    m.fits(base, U128, "base as u128")
    m.fits(quote, U128, "quote as u128")


@proof("transitions/amm/mod.rs", "integrated_hlp_curve_state_with_mark_nad")
def integrated_state(m):
    from z3 import Bool

    base, quote = m.signed("base_equity quote_equity", 128)
    base_frozen, quote_frozen = Bool("base_frozen"), Bool("quote_frozen")
    m.guard(Or(base >= 0, base_frozen), "require!(full_base_equity >= 0 || frozen)")
    m.guard(Or(quote >= 0, quote_frozen), "require!(full_quote_equity >= 0 || frozen)")
    m.fits(If(base_frozen, 0, base), U128, "full_base_equity as u128")
    m.fits(If(quote_frozen, 0, quote), U128, "full_quote_equity as u128")


# --- transitions/interest_ledger.rs and revenue.rs -----------------------------------------------


@proof("transitions/interest_ledger.rs", "split_with_fraction")
def split_with_fraction(m):
    amount, numerator, denominator, fraction = m.unsigned("amount numerator denominator fraction", U64)
    m.guard(denominator > 0, "require!(denominator > 0)")
    m.guard(numerator <= denominator, "require!(numerator <= denominator)")
    m.fits(amount * numerator, U128, "amount * numerator")
    whole, rest = m.divide(amount * numerator, denominator)
    m.fits(rest * U64, U128, "remainder << 64")
    part, _ = m.divide(rest * U64, denominator)
    m.holds(part < U64, "the fraction is below one")
    m.fits(part + fraction, U128, "the two fractions")
    more, kept = m.divide(part + fraction, IntVal(U64))
    m.fits(kept, U64, "fractional as u64 keeps the low word, and >> 64 uses the high one")
    m.holds(whole <= amount, "the whole part is at most the amount")
    m.fits(whole + more, U128, "whole + carry")


@proof("transitions/interest_ledger.rs", "credit_interest")
def credit_interest(m):
    bounded_minimum(m, m.unsigned("remaining", U128), U64 - 1, U64, "chunk as u64")


@proof("transitions/revenue.rs", "carry_bps_share")
def carry_bps_share(m):
    amount = m.unsigned("amount", U64)
    bps, remainder = m.unsigned("bps remainder", U16)
    m.fact(bps <= BPS, "callers: ProtocolAuctionSplit::is_valid, and require!(staking_vault_bps <= 10_000)")
    m.fact(remainder < BPS, "the stored remainder is one this function returned, or was just checked")
    scaled = amount * bps + remainder
    m.fits(scaled, U128, "amount * bps + remainder")
    share, kept = m.divide(scaled, IntVal(BPS))
    m.fits(kept, U16, "scaled % 10_000 as u16")
    m.holds(share <= amount, "the share is at most the amount")
    m.fits(share, U64, "scaled / 10_000 as u64")


@proof("transitions/revenue.rs", "quote_protocol_auction_settlement")
def auction_settlement(m):
    streamed = m.unsigned("streamed", U128)
    slots_per_day = constant("MS_PER_DAY") // constant("TARGET_MS_PER_SLOT")
    _, rest = m.divide(streamed, IntVal(slots_per_day))
    m.fits(rest, U64, "stream_remainder as u64")


# --- transitions/lending -------------------------------------------------------------------------


@proof("transitions/lending/mod.rs", "fee_discounted_contribution")
def fee_discounted_contribution(m):
    collateral = m.unsigned("collateral", U64)
    haircut = m.unsigned("haircut", U16)
    retained = BPS - minimum(haircut, BPS)
    m.fits(collateral * retained, U128, "collateral * retained")
    value, _ = m.divide(collateral * retained, IntVal(BPS))
    m.holds(value <= collateral, "a haircut never adds")
    m.fits(value, U64, "collateral as u64")


def factor_terms(m):
    raw = m.unsigned("raw", U128)
    kept = BPS - constant("LTV_BUFFER_BPS")
    factor = minimum(raw, MAX_FACTOR)
    m.fits(factor, U16, "liquidation_cf_bps as u16")
    m.fits(factor * kept, U32, "the product never saturates")
    maximum_factor, _ = m.divide(factor * kept, IntVal(BPS))
    m.fits(maximum_factor, U16, "max_cf_bps as u16")


@proof("transitions/lending/mod.rs", "dynamic_borrow_terms")
def dynamic_borrow_terms(m):
    factor_terms(m)


@proof("transitions/lending/preview.rs", "projection")
def projection(m):
    bounded_minimum(m, m.unsigned("raw", U128), MAX_FACTOR, U16, "liquidation_cf_bps as u16")


@proof("transitions/lending/liquidation.rs", "max_cf_bps_from_liquidation_cf")
def max_cf_bps(m):
    factor, kept = m.unsigned("factor", U16), BPS - constant("LTV_BUFFER_BPS")
    m.fits(factor * kept, U32, "the product never saturates")
    value, _ = m.divide(factor * kept, IntVal(BPS))
    m.fits(value, U16, "max_cf_bps as u16")


@proof("transitions/lending/mod.rs", "borrow_protection_health_bps_with_credit")
def borrow_protection(m):
    capacity, debt = m.unsigned("capacity debt", U128)
    m.guard(debt > 0, "debt_nad == 0 returns")
    health, _ = m.divide(capacity, debt)
    bounded_minimum(m, health, U64 - 1, U64, "health as u64")


@proof("transitions/lending/mod.rs", "accrue_side")
def accrue_side(m):
    rate, growth = m.unsigned("rate growth", U128)
    _, rest = m.divide(rate, IntVal(NAD))
    m.fits(rest, U64, "end_apr % NAD as u64")
    markup = m.unsigned("markup", U16)
    stored = m.unsigned("stored", U64)
    m.guard(markup > 0, "markup > 0")
    m.fits(markup * U64, U128, "markup << 64")
    denominator = (BPS + markup) * NAD
    m.fits(denominator, U64, "the denominator is far below 2^64")
    _, remainder = m.divide(growth * markup * U64, denominator)
    m.fits(remainder * U64, U128, "rem << 64")
    part, _ = m.divide(remainder * U64, denominator)
    m.holds(part < U64, "the fraction is below one")
    more, kept = m.divide(part + stored, IntVal(U64))
    m.fits(kept, U64, "fraction as u64 keeps the low word, and >> 64 uses the high one")
    m.holds(more <= 1, "the carry is at most one")


@proof("transitions/lending/liquidation.rs", "liquidation_terms_with_pricing_and_credit")
def liquidation_terms(m):
    floor, shortfall = m.unsigned("floor shortfall", U128)
    bounded_minimum(m, floor, U64 - 1, U64, "liquidation_health_floor_bps as u64")
    room = minimum(m.unsigned("room", U64), constant("LIQUIDATION_MAX_INCENTIVE_BPS"))
    incentive = minimum(maximum(shortfall, constant("LIQUIDATION_INCENTIVE_BPS")), room)
    m.fits(incentive, U16, "liquidation_incentive_bps as u16")


@proof("transitions/lending/mod.rs", "is_position_liquidatable_with_risk_and_credit")
def is_position_liquidatable(m):
    # Amounts are counted in 10^-scale tokens, and `gap` is how far that exceeds a mint's decimals.
    debt, value, factor = m.unsigned("debt value factor", U128)
    m.fact(debt < U64 * 10**15, "a debt is a u64 amount, here with a scale gap of at most 15 decimals")
    m.fact(factor <= MAX_FACTOR, "stored collateral factors are at most the maximum")
    m.fits(debt * BPS, U128, "debt * 10_000 does not saturate")
    clamped = minimum(value * factor, U128 - 1)
    m.holds((debt * BPS >= clamped) == (debt * BPS >= value * factor), "the comparison is exact")


# --- transitions/outflow.rs ----------------------------------------------------------------------


@proof("transitions/outflow.rs", "decay_nad")
def decay_nad(m):
    ln2 = constant("NATURAL_LOG_OF_TWO_NAD")
    half_life = m.unsigned("half_life", U64)
    hour = constant("MS_PER_DAY") // 24
    m.fact(And(half_life >= hour, half_life <= 72 * hour), "all inherited or validated breaker half-lives")
    m.holds(maximum(half_life, 1) <= (U64 - 1) // ln2, "the const assertion covers the full range")
    dt = m.unsigned("dt", U64)
    _, rest = m.divide(dt, maximum(half_life, 1))
    m.fits(rest * ln2, U64, "(dt % half_life_ms).wrapping_mul(ln 2) does not wrap")
    y, _ = m.divide(rest * ln2, maximum(half_life, 1))
    m.holds(y < NAD, "y is below one")
    series, term = m.unsigned("series", NAD + 1), m.unsigned("term", 9)
    m.fact(term >= 1, "terms 1..=8")
    m.fits(y * series, U64, "y.wrapping_mul(series) does not wrap, with series at most NAD by induction")
    m.fits(term * NAD, U64, "term.wrapping_mul(NAD) does not wrap")
    step, _ = m.divide(y * series, term * NAD)
    m.holds(And(step <= NAD, NAD - step <= NAD), "the next series stays in 0..=NAD")


@proof("transitions/outflow.rs", "advance")
def outflow_advance(m):
    observed, floor, alpha = m.unsigned("observed floor alpha", U128)
    m.fact(observed <= 3 * (U64 - 1), "the sum of three vault balances")
    m.fact(floor <= 3 * (U64 - 1) * NAD, "induction: a floor lies between earlier observations")
    m.fact(alpha <= NAD, "Lean decay_bounds")
    m.fits(observed * NAD, U128, "the observation never saturates")
    distance = If(observed * NAD < floor, floor - observed * NAD, observed * NAD - floor)
    m.fits(distance * alpha, U128, "the weighted distance never saturates")
    step, _ = m.divide(distance * alpha, IntVal(NAD))
    m.holds(step <= distance, "a step is at most the distance")
    following = If(observed * NAD < floor, observed * NAD + step, observed * NAD - step)
    m.holds(And(following >= 0, following <= 3 * (U64 - 1) * NAD), "the next floor is in range")
    # refill_terms compares the two ratios before rounding the release.
    # A cap after division by BPS is at most max(floor, one atom).
    day = constant("MS_PER_DAY")
    m.fits(following * BPS, U128, "the emergency ceiling numerator fits")
    m.fits(maximum(following, NAD) * 3 * day, U128, "both refill cross-products fit through 72 hours")
    m.fits(IntVal((3 * day - 1) * (3 * day)), U64, "fractional carry rescaling fits for both periods")


def outflow_cap(m):
    floor = m.unsigned("floor", U128)
    cap_bps, operator_cap = m.unsigned("cap_bps", U16), m.unsigned("operator_cap", U64)
    m.fact(floor <= 3 * (U64 - 1) * NAD, "proved in `advance`")
    operator_floor = floor * constant("OUTFLOW_OPERATOR_FLOOR_BPS", "state/market.rs")
    m.fits(floor * cap_bps, U128, "the share cap never saturates")
    m.fits(operator_floor, U128, "the operator floor never saturates")
    m.fits(operator_cap * NAD * BPS, U128, "the operator cap never saturates")
    absolute = maximum(operator_cap * NAD * BPS, operator_floor)
    cap = If(operator_cap > 0, minimum(floor * cap_bps, absolute), floor * cap_bps)
    return maximum(cap, NAD * BPS)


@proof("transitions/outflow.rs", "cap_scaled")
def cap_scaled(m):
    outflow_cap(m)


@proof("transitions/outflow.rs", "commit_outflows")
def commit_outflows(m):
    cap, level = outflow_cap(m), m.unsigned("level", U128)
    share = Int("share")
    m.fact(Or(And(share >= 5000, share <= 9000), share == BPS), "configured or inherited lane, or full burst")
    m.holds(cap * share < U128 - 1, "the limit never saturates")
    over = minimum(level * BPS * BPS, U128 - 1) > cap * share
    m.holds(over == (level * BPS * BPS > cap * share), "a saturated level is still over the limit")


# --- transitions/leverage, hLP, tranches, market configuration -----------------------------------


@proof("transitions/leverage.rs", "leverage_closeout_value_with_fee")
def closeout_time(m):
    bounded_minimum(m, m.unsigned("duration", U64), 2**63 - 1, 2**63, "duration as i64")


@proof("transitions/leverage_margins.rs", "leverage_reference_protection_health")
def reference_protection(m):
    bounded_minimum(m, m.unsigned("health", U128), U64 - 1, U64, "health as u64")


@proof("transitions/liquidity/hlp/engine.rs", "deposit_single_sided")
def deposit_single_sided(m):
    start, end, paid = m.unsigned("start end paid", U64)
    m.fact(paid <= start, "the rebuild's interest paid is current_debt.saturating_sub(debt_principal), the debt at the start")
    m.fits(maximum(end - start + paid, 0), U64, "borrowed_amount as u64")


@proof("transitions/liquidity/hlp/engine.rs", "apply_concentrated_hlp_recovery")
def concentrated_recovery(m):
    saturated_subtrahend(
        m,
        "the exempt sum only enters actual_debt.saturating_sub(..) in quote_hlp_recovery, with a u64 debt",
    )


@proof("transitions/liquidity/hlp/harvest.rs", "split_hlp_leftover")
def split_hlp_leftover(m):
    leftover, supply, principal = m.unsigned("leftover hlp_supply principal", U64)
    forfeited = m.unsigned("forfeited_hlp_supply", U64)
    m.fact(principal == supply + forfeited, "principal_supply() is hlp_supply + forfeited_hlp_supply, checked")
    m.guard(principal != supply, "principal != vault.hlp_supply")
    scaled, _ = m.divide(leftover * supply, principal)
    m.holds(scaled <= leftover, "a share of the leftover is at most the leftover")
    m.fits(scaled, U64, "the live leftover fits the checked conversion")
    due = leftover - scaled
    cash = m.unsigned("cash", U64)
    paid = minimum(cash, due)
    m.fits(due, U64, "the complement fits the checked subtraction")
    m.fits(cash - paid, U64, "protocol payment cannot overdraw cash")
    m.holds(scaled + paid + (due - paid) == leftover, "holders, paid and waived partition gross")


@proof("transitions/liquidity/hlp/flash.rs", "price_hlp_flash_recovery")
def flash_recovery(m):
    gap, opposite = m.unsigned("gap opposite", U64)
    m.guard(opposite > 0, "opposite == 0 returns the maximum")
    file = "transitions/liquidity/hlp/recovery.rs"
    most = constant("HLP_RECOVERY_MAX_DISCOUNT_BPS", file)
    scaled = gap * constant("HLP_RECOVERY_SAFE_DENOMINATOR", file) * most
    m.fits(scaled, U128, "the scaled gap")
    discount, _ = m.divide(scaled, opposite)
    bounded_minimum(m, discount, most, U16, "the discount as u16")
    saturated_subtrahend(m, "the exempt sum only enters gap.saturating_sub(..), with a u64 gap")


@proof("transitions/liquidity/hlp/rounding.rs", "trade_rounding")
def trade_rounding(m):
    fee, shares, supply = m.unsigned("senior_fee shares senior_supply", U64)
    m.fact(
        shares <= maximum(supply, 1),
        "senior supply = srlp_supply - forfeited - the vaults' left-out srLP - junior reserve shares, and "
        "srlp_supply is ordinary srLP, which holds the forfeited units and the junior reserve, plus both "
        "vaults' srLP: so it is at least both vaults' fee srLP together",
    )
    earned, _ = m.divide(fee * shares, maximum(supply, 1))
    m.holds(earned <= fee, "a share of the fee is at most the fee")
    m.fits(earned, U64, "earned as u64")


@proof("transitions/liquidity/hlp/integrated.rs", "reconstructed_curve_point")
def reconstructed_curve_point(m):
    clamped_at_zero(m, "base", "quote")


@proof("transitions/liquidity/hlp/integrated.rs", "book_ordinary")
def book_ordinary(m):
    offset = m.signed("offset", 128)
    m.guard(offset >= 0, "offset >= 0")
    m.fits(offset, U128, "offset as u128")


def seconds_since_start(m):
    now, start = m.signed("now start", 64)
    elapsed = minimum(maximum(now - start, -(2**63)), 2**63 - 1)
    return now, start, elapsed


def elapsed_seconds(m):
    _, _, elapsed = seconds_since_start(m)
    m.fits(maximum(elapsed, 0), U64, "elapsed as u64")


@proof("transitions/market_config.rs", "effective_base_fee_bps_at")
def base_fee_at(m):
    elapsed_seconds(m)


@proof("transitions/market_config.rs", "effective_market_cap_fee_bps_at")
def market_cap_fee_at(m):
    elapsed_seconds(m)


@proof("transitions/market_config.rs", "effective_base_fee_bps_for_swap_at")
def base_fee_for_swap(m):
    elapsed_seconds(m)


@proof("transitions/market_config.rs", "launch_rate_limit_active_for_swap")
def launch_rate_limit(m):
    now, start, elapsed = seconds_since_start(m)
    m.guard(now >= start, "unix_timestamp < start_time returns")
    m.fits(elapsed, U64, "elapsed as u64")


@proof("transitions/market_config.rs", "assert_launch_settings_unchanged_after_start")
def launch_settings(m):
    bounded_minimum(m, m.unsigned("duration", U64), 2**63 - 1, 2**63, "duration as i64")


@proof("transitions/tranches/market.rs", "absorb_funded_credit_loss")
def absorb_funded_credit_loss(m):
    loss, unabsorbed = m.unsigned("loss", U64), m.unsigned("unabsorbed", U128)
    m.fits(maximum(loss - unabsorbed, 0), U64, "the remaining loss as u64")


@proof("instructions/operator_revenue.rs", "handle")
def operator_revenue(m):
    bounded_minimum(m, m.unsigned("claimable", U128), m.unsigned("max_debit", U64), U64, "request as u64")


# -------------------------------------------------------------------------------------------------


def run(body, skip=None):
    machine = Machine(skip)
    body(machine)
    if skip is None:
        machine.consistent()
    return machine


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("words", nargs="*")
    parser.add_argument("--guards", action="store_true", help="delete each guard in turn")
    options = parser.parse_args()
    started, claims, failures = time.time(), 0, 0
    chosen = [k for k in PROOFS if not options.words or any(w in k[1] for w in options.words)]
    for key in chosen:
        file, function = key
        try:
            machine = run(PROOFS[key])
        except Failed as error:
            failures += 1
            print(f"FAILED  {file} {function}: {error}")
            continue
        claims += machine.claims
        print(f"proved  {file} {function} ({machine.claims})")
        for guard in dict.fromkeys(machine.guards) if options.guards else ():
            try:
                run(PROOFS[key], skip=guard)
                print(f"          without `{guard}`: still proved")
            except Failed as error:
                print(f"          without `{guard}`: {error}")
    seconds = time.time() - started
    print(f"{claims} claims in {len(chosen) - failures} functions proved, {failures} failed, {seconds:.0f} s")
    sys.exit(1 if failures or not chosen else 0)


if __name__ == "__main__":
    main()
