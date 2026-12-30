/** Creation defaults. The operator may tune future controller dynamics after notice. */
export const RISK_RATE_DEFAULTS = Object.freeze({
  lowerSignalNad: 50_000_000,
  upperSignalNad: 62_500_000,
  lowerUtilizationBps: 7_500,
  upperUtilizationBps: 8_000,
  halfLifeMs: 14 * 24 * 60 * 60 * 1_000,
  initialAprNad: 40_000_000,
});

/** Junior and total covered value use one numeraire. The remaining inputs are
 * atoms of this asset. assetDebt includes hLP funding. Pass its hLP component
 * from the lending preview for every asset with funding. */
export function riskCoverageSignalNad(
  juniorFundedValue: bigint,
  totalCoveredDebtValue: bigint,
  assetDebt: bigint,
  assetCash: bigint,
  assetHlpFundingDebt: bigint = 0n
): bigint | null {
  if ([juniorFundedValue, totalCoveredDebtValue, assetDebt, assetCash, assetHlpFundingDebt].some(v => v < 0n)) {
    throw new Error("Coverage inputs cannot be negative");
  }
  if (assetHlpFundingDebt > assetDebt) throw new Error("Asset funding exceeds total asset debt");
  if (assetDebt === 0n) return null;
  if (totalCoveredDebtValue === 0n) throw new Error("Covered debt value is zero for an indebted asset");
  // The controller rounds utilization up. Display and governance still round down.
  const publicDebt = assetDebt - assetHlpFundingDebt;
  const supplied = publicDebt + assetCash;
  const utilizationBps = publicDebt === 0n ? 0n : (publicDebt * 10_000n + supplied - 1n) / supplied;
  return juniorFundedValue * ((10_000n - utilizationBps) * 100_000n) / totalCoveredDebtValue;
}
