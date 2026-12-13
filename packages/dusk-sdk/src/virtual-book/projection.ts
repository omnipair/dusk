import { marketAmountDecimals } from "../amounts.js";
import { PRICE_SCALE } from "../constants.js";
import type { DuskVirtualBookSnapshot } from "./market.js";

export interface VirtualBookLevel {
  price: number;
  size: number;
  total: number;
  quoteSize: number;
  quoteTotal: number;
  averagePrice: number;
  impactPercent: number;
  feePercent: number;
  surchargePercent: number;
}
export interface VirtualBookView {
  market: string;
  baseMint: string;
  quoteMint: string;
  mid: number;
  step: number;
  bids: VirtualBookLevel[];
  asks: VirtualBookLevel[];
  slot: number;
  concentrated: boolean;
}

/** Scale of the curve square-root price coordinate: the cached band bounds
 * are sqrt(price) * SQRT_SCALE, the price itself at `PRICE_SCALE`. */
const SQRT_SCALE = PRICE_SCALE;
/** A top band narrower than this share of one grid step merges into the next
 * row, so a price resting just inside a grid line never draws a sliver. */
const MIN_TOP_BAND = 0.1;
const n = (value: { toString(): string }) => BigInt(value.toString());
type Layer = { liquidity: bigint; lower: bigint; upper: bigint };

/** Sampling projection of curve.rs::nested_point_at_sqrt_price (math revision 1).
 * Inventory deltas select cumulative inputs for native swap previews. These
 * pre-fee samples are never rendered as the user-facing book.
 */
export function virtualCurvePoint(tail: bigint, layers: readonly Layer[], sqrt: bigint) {
  if (tail <= 0n || sqrt <= 0n) throw new Error("Invalid depth curve");
  let base = (tail * SQRT_SCALE) / sqrt,
    quote = (tail * sqrt) / SQRT_SCALE;
  for (const { liquidity: l, lower, upper } of layers) {
    if (l < 0n || lower <= 0n || upper <= lower) throw new Error("Invalid depth range");
    const s = sqrt < lower ? lower : sqrt > upper ? upper : sqrt;
    base += (l * SQRT_SCALE) / s - (l * SQRT_SCALE) / upper;
    quote += (l * s) / SQRT_SCALE - (l * lower) / SQRT_SCALE;
  }
  return { base, quote };
}

export function projectDuskVirtualBookCurve(
  snapshot: DuskVirtualBookSnapshot | null,
  groupingBps = 10,
  count = 12
): VirtualBookView | null {
  if (!snapshot) return null;
  if (
    ![5, 10, 25, 50, 100].includes(groupingBps) ||
    !Number.isInteger(count) ||
    count < 1 ||
    count > 50
  )
    throw new Error("Invalid depth grouping");
  const { account, preview } = snapshot;
  const c = account.amm.concentratedCurveCache;
  if (c.mathRevision !== 1) throw new Error("Unknown depth curve revision");
  const base = n(preview.amm.ordinaryBaseReserveNad);
  const quote = n(preview.amm.ordinaryQuoteReserveNad);
  if (base <= 0n || quote <= 0n) return null;
  const concentrated = n(c.concentratedLiquidity);
  let tail = n(c.tailLiquidity);
  if (tail <= 0n || concentrated < 0n) throw new Error("Invalid depth curve");
  if (concentrated === 0n) {
    // curve.rs::effective_reserves/quote_exact_in uses the live reserve
    // product for CPMM. Conservative output rounding can grow that product
    // without changing the cached liquidity. Reconstruct sqrt(x*y) instead
    // of treating the original cache as the current trading invariant.
    const product = base * quote;
    let root = product;
    let next = (root + 1n) / 2n;
    while (next < root) {
      root = next;
      next = (root + product / root) / 2n;
    }
    tail = root;
  }
  const layers: Layer[] =
    concentrated === 0n
      ? []
      : c.fadeWidthBps === 0
        ? [
            {
              liquidity: concentrated,
              lower: n(c.coreLowerSqrtPriceE18),
              upper: n(c.coreUpperSqrtPriceE18),
            },
          ]
        : [
            {
              liquidity: (concentrated + 1n) / 2n,
              lower: n(c.coreLowerSqrtPriceE18),
              upper: n(c.coreUpperSqrtPriceE18),
            },
            {
              liquidity: concentrated / 2n,
              lower: n(c.outerLowerSqrtPriceE18),
              upper: n(c.outerUpperSqrtPriceE18),
            },
          ];
  const point = (sqrt: bigint) => virtualCurvePoint(tail, layers, sqrt);
  // Invert the current ordinary base inventory. Lending EMA / last fill are
  // not the current AMM marginal price and cannot anchor this book.
  let lo = 1n,
    hi = SQRT_SCALE;
  for (let i = 0; point(hi).base > base; i++) {
    if (i > 128) throw new Error("Depth curve is outside supported domain");
    hi *= 2n;
  }
  while (hi - lo > 1n) {
    const middle = (lo + hi) / 2n;
    if (point(middle).base > base) lo = middle;
    else hi = middle;
  }
  const anchor = point(hi);
  // A different curve implementation must fail closed, not draw plausible depth.
  // The reserves sit between two adjacent square-root coordinates, lo and hi,
  // so their quote must lie between those two points' quotes. One step moves
  // quote by a share 1/sqrt of it, below 1e-9 at every price since the
  // coordinate is at least 1e9; the 10 ppm tolerance on both ends covers
  // rounding.
  const tolerance = quote / 100_000n + 100n;
  if (quote + tolerance < point(lo).quote || quote > anchor.quote + tolerance)
    throw new Error("Depth curve does not match the current reserves");
  const mid = (Number(hi) / Number(SQRT_SCALE)) ** 2;
  // Nominal row width at the mid. Rows themselves follow the grid below.
  const step = (mid * groupingBps) / 10_000;
  // Rows are bands of a fixed geometric price grid through the sticky
  // centre, centre * (1 + grouping)^k. A trade inside the top band only trims
  // that row: every deeper row keeps its boundaries until the centre moves.
  const centre = Number(preview.amm.centerPriceE18.toString()) / Number(PRICE_SCALE);
  if (!(centre > 0) || !Number.isFinite(centre)) throw new Error("Invalid depth centre");
  const ratio = 1 + groupingBps / 10_000;
  const position = Math.log(mid / centre) / Math.log(ratio);
  const firstAsk = Math.floor(position + MIN_TOP_BAND) + 1;
  const firstBid = Math.ceil(position - MIN_TOP_BAND) - 1;
  const gridPrice = (k: number) => centre * ratio ** k;
  const cashBase =
    Number(preview.base.cashReserve.toString()) / 10 ** account.baseSide.assetDecimals;
  const cashQuote =
    Number(preview.quote.cashReserve.toString()) / 10 ** account.quoteSide.assetDecimals;
  // Curve inventories are market-scale amounts; cash is raw token atoms.
  const amountDecimals = marketAmountDecimals(account);
  const amountUnit = 10 ** amountDecimals;
  const cashBaseNad =
    n(preview.base.cashReserve) * 10n ** BigInt(amountDecimals - account.baseSide.assetDecimals);
  const cashQuoteNad =
    n(preview.quote.cashReserve) * 10n ** BigInt(amountDecimals - account.quoteSide.assetDecimals);
  const side = (direction: 1 | -1) => {
    const levels: VirtualBookLevel[] = [];
    let previousBase = 0,
      previousQuote = 0;
    for (let i = 1; i <= count; i++) {
      let price = gridPrice(direction === 1 ? firstAsk + i - 1 : firstBid - i + 1);
      if (!(price > 0) || !Number.isFinite(price)) break;
      let targetSqrt = BigInt(Math.max(1, Math.floor(Math.sqrt(price) * Number(SQRT_SCALE))));
      const exceedsCash = (s: bigint) => {
        const p = point(s);
        return direction === 1
          ? anchor.base - p.base > cashBaseNad
          : anchor.quote - p.quote > cashQuoteNad;
      };
      const clipped = exceedsCash(targetSqrt);
      if (clipped) {
        // Include the final partial bucket instead of hiding executable cash
        // whenever it is smaller than the selected price step.
        let lower = direction === 1 ? hi : targetSqrt;
        let upper = direction === 1 ? targetSqrt : hi;
        while (upper - lower > 1n) {
          const middle = (lower + upper) / 2n;
          if (exceedsCash(middle) === (direction === 1)) upper = middle;
          else lower = middle;
        }
        targetSqrt = direction === 1 ? lower : upper;
        price = (Number(targetSqrt) / Number(SQRT_SCALE)) ** 2;
      }
      const target = point(targetSqrt);
      const total =
        Number(direction === 1 ? anchor.base - target.base : target.base - anchor.base) / amountUnit;
      const quoteTotal =
        Number(direction === 1 ? target.quote - anchor.quote : anchor.quote - target.quote) / amountUnit;
      // Never show borrowed/virtual inventory as withdrawable output cash.
      if (
        total <= previousBase ||
        quoteTotal <= previousQuote ||
        (direction === 1 && total > cashBase) ||
        (direction === -1 && quoteTotal > cashQuote)
      )
        break;
      const averagePrice = quoteTotal / total;
      levels.push({
        price,
        size: total - previousBase,
        total,
        quoteSize: quoteTotal - previousQuote,
        quoteTotal,
        averagePrice,
        impactPercent: Math.abs(averagePrice / mid - 1) * 100,
        feePercent: 0,
        surchargePercent: 0,
      });
      previousBase = total;
      previousQuote = quoteTotal;
      if (clipped) break;
    }
    return levels;
  };
  if (![mid, step, cashBase, cashQuote].every(Number.isFinite))
    throw new Error("Nonfinite depth values");
  return {
    market: snapshot.market,
    baseMint: account.baseSide.assetMint.toBase58(),
    quoteMint: account.quoteSide.assetMint.toBase58(),
    mid,
    step,
    bids: side(-1),
    asks: side(1),
    slot: snapshot.slot,
    concentrated: concentrated > 0n,
  };
}

/** Native cumulative swap quotes are alternatives against unchanged market state.
 * Differences between adjacent cumulative quotes form the displayed price levels;
 * this includes nonlinear fees without charging each bucket as a separate swap.
 */
export function projectDuskVirtualBook(
  snapshot: import("./quotes.js").DuskVirtualBookQuotes | null
): VirtualBookView | null {
  if (!snapshot) return null;
  const { account, quotes, mid, groupingBps } = snapshot;
  const side = (name: "bids" | "asks") => {
    let previousBase = 0,
      previousQuote = 0;
    const rows: VirtualBookLevel[] = [];
    for (const quote of quotes[name]) {
      const input = n(quote.preview.exactAssetIn);
      const output = n(quote.preview.amountOut) - quote.outputTransferFee;
      const total = Number(name === "bids" ? input : output) / 10 ** account.baseSide.assetDecimals;
      const quoteTotal =
        Number(name === "bids" ? output : input) / 10 ** account.quoteSide.assetDecimals;
      const size = total - previousBase;
      const quoteSize = quoteTotal - previousQuote;
      // A larger input that buys no additional output cannot add book depth.
      if (size <= 0 || quoteSize <= 0) break;
      const averagePrice = quoteTotal / total;
      const row = {
        price: quoteSize / size,
        size,
        total,
        quoteSize,
        quoteTotal,
        averagePrice,
        impactPercent: Math.abs(averagePrice / mid - 1) * 100,
        feePercent: Number(quote.preview.totalFeeRateNad.toString()) / 1e7,
        surchargePercent:
          Number(n(quote.preview.divergenceFeeRateNad) + n(quote.preview.volatilityFeeRateNad)) /
          1e7,
      };
      if (!Object.values(row).every(Number.isFinite))
        throw new Error("Nonfinite native depth values");
      rows.push(row);
      previousBase = total;
      previousQuote = quoteTotal;
    }
    return rows;
  };
  return {
    market: snapshot.market,
    baseMint: account.baseSide.assetMint.toBase58(),
    quoteMint: account.quoteSide.assetMint.toBase58(),
    mid,
    step: (mid * groupingBps) / 10_000,
    bids: side("bids"),
    asks: side("asks"),
    slot: snapshot.slot,
    concentrated: n(account.amm.concentratedCurveCache.concentratedLiquidity) > 0n,
  };
}
