import { MAX_LAUNCH_PRICE_E18, MIN_AMOUNT_DECIMALS, MIN_LAUNCH_PRICE_E18, PRICE_SCALE } from "./constants.js";
import { assertCurrentMarketLayout } from "./market-layout.js";
import { transferInverseFee, type TransferFeeNotice } from "./transfer-fees.js";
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

/** The quote reserve credit a first deposit of `baseAmount` base atoms needs
 * at the market's launch price (`amm.launchReferencePriceE18`), as the
 * program computes it: `ceil(base * price / PRICE_SCALE)` on amounts at the
 * market amount scale, rounded up to whole quote atoms. The program also
 * accepts one atom less, and nothing lower, and the price the deposit seeds
 * must lie within 10 bps of the launch price. This is the credit after any
 * Token-2022 transfer fee, not the `quoteDepositAmount` to send: for that use
 * `firstDepositQuoteDeposit`. A market without a launch price takes its price
 * from the first deposit. */
export function firstDepositQuoteCredit(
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

/** The `quoteDepositAmount` for the first `addLiquidity` of `baseAmount` base
 * atoms: the credit `firstDepositQuoteCredit` grossed up by the quote mint's
 * transfer fee, as the program grosses it up, or the credit itself without a
 * fee. The program clamps a larger amount to that same transfer, so pass more
 * when a scheduled fee change may take effect before the deposit lands. */
export function firstDepositQuoteDeposit(
  market: Pick<Market, "version" | "baseSide" | "quoteSide" | "amm">,
  baseAmount: bigint,
  quoteTransferFee?: TransferFeeNotice
): bigint {
  const credit = firstDepositQuoteCredit(market, baseAmount);
  return quoteTransferFee ? credit + transferInverseFee(credit, quoteTransferFee) : credit;
}

function ceilDiv(numerator: bigint, denominator: bigint): bigint {
  return (numerator + denominator - 1n) / denominator;
}
