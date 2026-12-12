import { MAX_LAUNCH_PRICE_E18, MIN_AMOUNT_DECIMALS, MIN_LAUNCH_PRICE_E18, PRICE_SCALE } from "./constants.js";
import { assertCurrentMarketLayout } from "./market-layout.js";
import type { Market } from "./type-aliases.js";

/** Decimal precision of normalized quantities in this market (curve depth,
 * hLP NAV/exposure, and debt/collateral values, including legacy `_nad` fields).
 * Prices (`*_e18` fields) use `PRICE_SCALE`; interest rates, per-share
 * ratios, and configured launch buy-size references remain scaled by 1e9.
 * Token balances, deposits, withdrawals, fees, and debt amounts use raw atoms.
 * Throws `DuskUnsupportedMarketLayoutError` for a market at any layout other
 * than `MARKET_LAYOUT_VERSION`, whose quantities this scale does not describe.
 */
export function marketAmountDecimals(
  market: Pick<Market, "version" | "baseSide" | "quoteSide">
): number {
  assertCurrentMarketLayout(market);
  return Math.max(MIN_AMOUNT_DECIMALS, market.baseSide.assetDecimals, market.quoteSide.assetDecimals);
}

/** Throws unless `priceE18` is a price a market may launch at: from
 * `MIN_LAUNCH_PRICE_E18` (1e-12) to `MAX_LAUNCH_PRICE_E18` (1e12) quote per
 * whole base token, at `PRICE_SCALE`. */
export function assertSupportedLaunchPrice(priceE18: bigint, label = "launch price"): void {
  if (priceE18 < MIN_LAUNCH_PRICE_E18 || priceE18 > MAX_LAUNCH_PRICE_E18)
    throw new RangeError(`${label} must be from 1e-12 to 1e12 quote per whole base token (${MIN_LAUNCH_PRICE_E18}-${MAX_LAUNCH_PRICE_E18} at PRICE_SCALE)`);
}

/** Quote atoms a first deposit of `baseAmount` base atoms pays at the market's
 * launch price (`amm.launchReferencePriceE18`), as the program computes it:
 * `ceil(base * price / PRICE_SCALE)` on amounts at the market amount scale,
 * rounded up to whole quote atoms. Pass this as the quote of the first
 * `addLiquidity`; the program also accepts one atom less, and nothing lower.
 * A market without a launch price takes its price from the first deposit. */
export function firstDepositQuoteAmount(
  market: Pick<Market, "version" | "baseSide" | "quoteSide" | "amm">,
  baseAmount: bigint
): bigint {
  const price = BigInt(market.amm.launchReferencePriceE18.toString());
  if (price === 0n) throw new RangeError("market has no launch price; the first deposit sets it");
  if (baseAmount <= 0n || baseAmount > 0xffffffffffffffffn) throw new RangeError("baseAmount must be a positive u64");
  const decimals = marketAmountDecimals(market);
  const base = baseAmount * 10n ** BigInt(decimals - market.baseSide.assetDecimals);
  const quote = ceilDiv(base * price, PRICE_SCALE);
  return ceilDiv(quote, 10n ** BigInt(decimals - market.quoteSide.assetDecimals));
}

function ceilDiv(numerator: bigint, denominator: bigint): bigint {
  return (numerator + denominator - 1n) / denominator;
}
