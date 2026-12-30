// Continuous, one-segment CPMM model. The input vault pays in its target
// token. The model never reads a wallet, a market account or a network.
export function compare({
  reserve = 1_000_000, ordinaryAdd = 0, hlp = 500_000, gross = 100_000,
  feeBps = 30, protocolBps = 0, juniorBps = 0, roundingReserve = 0,
  ordinaryAge = 0, hlpAge = 12_000, halfLife = 300,
  lossBps = 10, priorLoss = 0, hedgeDiscountBps = 0,
} = {}) {
  const values = [reserve, ordinaryAdd, hlp, gross, feeBps, protocolBps, juniorBps,
    roundingReserve, ordinaryAge, hlpAge, halfLife, lossBps, priorLoss, hedgeDiscountBps];
  if (!values.every(v => Number.isFinite(v) && v >= 0) ||
      !reserve || !gross || !halfLife || feeBps > 5000 || protocolBps > 4999 ||
      juniorBps > 10000 || lossBps > 10000 || hedgeDiscountBps >= 10000) throw new RangeError('Invalid scenario');

  const R = reserve + ordinaryAdd;
  const pending = ordinaryAdd * 2 ** (-ordinaryAge / halfLife);
  const H = hlp * (1 - 2 ** (-hlpAge / halfLife));
  const mature = R - pending;
  const fee = gross * feeBps / 10000;
  const x = gross - fee;
  // Exact fee in input units. Keep the existing half-of-gross limit.
  const surcharge = Math.min(gross / 2 - fee, x * x * pending / (R * mature + x * pending));
  const base = x - surcharge;
  const protocol = fee * protocolBps / 10000;
  const junior = (fee - protocol) * juniorBps / 10000;
  const senior = fee - protocol - junior;
  const earned = senior * hlp / (R + hlp);
  const available = Math.min(
    Math.max(0, senior * H / (R + hlp) - roundingReserve),
    Math.max(0, fee - 2 * protocol)
  );
  // Apply the hLP depth multiplier after the ordinary maturity fee. Both
  // policies use the same real reserves, gross trade and input currency.
  const out = (r, a) => r * a / (r + a);
  const mark = (r, a) => (r / (r + a)) ** 2;
  const targetOut = out(R + H, base);
  const targetMark = mark(R + H, base);
  const z = base * H / (R + H);
  const required = z < R ? base * z / (R - z) : Infinity;
  const remaining = Math.max(0, H * lossBps / 10000 - priorLoss);

  // A second, conditional route: actually trade on R+H, then sell input to
  // an independent counterparty for the missing borrowed token. This route
  // cannot be funded by assuming a second execution at the pool's own mark.
  const T = R + H;
  const d = hedgeDiscountBps / 10000;
  const quad = H / ((1 - d) * T * T);
  const linear = 1 + H * d / ((1 - d) * T);
  function matched(principalLimit) {
    const budget = available + principalLimit;
    // u + max(0, cost(u) - budget) = base. Stable positive root.
    const amount = base + budget;
    const u = Math.min(base, 2 * amount / (linear + Math.sqrt(linear * linear + 4 * quad * amount)));
    const t = u / T;
    const price = mark(T, u);
    const output = out(T, u);
    const quoteNeeded = H * t / (1 + t);
    const soldToHedge = quoteNeeded / (price * (1 - d));
    const cost = H * t * (t + d) / (1 - d);
    const feeUsed = Math.min(available, cost);
    const loss = Math.min(principalLimit, Math.max(0, cost - feeUsed));
    const traderCharge = base - u;
    // Removing LP shares to source base also releases their quote claim.
    // Both the released quote and external proceeds pay down indexed debt.
    const removedBase = H * t + loss;
    const releasedQuote = removedBase * price;
    const equity = H - loss;
    const oppositeClaim = equity * price;
    const debt = H - quoteNeeded - releasedQuote;
    return {
      net: u, output, price, gain: output - out(R, base), traderCharge,
      feeUsed, feeLeft: earned - feeUsed, loss, equity, oppositeClaim, debt,
      quoteNeeded, soldToHedge, removedBase, releasedQuote, cost,
      lossBps: hlp === 0 ? 0 : loss / hlp * 10000,
      withinFeeCap: u >= gross / 2,
      invariant: (R * (1 + t)) * (R / (1 + t)),
    };
  }

  function settle(feeLimit, principalLimit) {
    const feeUsed = Math.min(required, feeLimit);
    const loss = Math.min(required - feeUsed, principalLimit);
    const net = base + feeUsed + loss;
    const output = out(R, net);
    const price = mark(R, net);
    // Endpoint hedge in a frictionless pool. Cash headroom, rounding and
    // carrying unpaid funding are deliberately outside this comparison.
    const equity = hlp - loss;
    const oppositeClaim = equity * price;
    const indexedDebtAfterRebuild = oppositeClaim;
    return {
      net, output, price, feeUsed, loss, equity, oppositeClaim, indexedDebtAfterRebuild,
      feeLeft: earned - feeUsed, gain: output - out(R, base),
      shortfall: Math.max(0, targetOut - output),
      lossBps: hlp === 0 ? 0 : loss / hlp * 10000,
      invariant: (R + net) * (R - output),
    };
  }
  return {
    R, pending, H, gross, fee, surcharge, protocol, junior, earned,
    ordinaryFees: senior - earned, available, remaining, required,
    targetOut, targetMark, uncappedLoss: Math.max(0, required - available),
    current: settle(0, 0), feesOnly: settle(available, 0),
    bounded: settle(available, remaining),
    matchedFees: matched(0), matchedBounded: matched(remaining),
    fullHedgeCost: quad * base * base + (linear - 1) * base,
  };
}
