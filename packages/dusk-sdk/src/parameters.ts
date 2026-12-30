import * as anchorNamespace from "@coral-xyz/anchor";
import { type BN } from "@coral-xyz/anchor";
import type { DuskDefinedInput } from "./instruction-args.js";

import {
  MAX_PROPOSAL_DESCRIPTION_BYTES,
  MAX_PROPOSAL_DESCRIPTION_URI_BYTES,
  MAX_PROPOSAL_TITLE_BYTES,
  PROPOSAL_METADATA_VERSION,
} from "./constants.js";
import { sha256 } from "./hash.js";

import type { IntegerLike } from "./referral.js";
export type { IntegerLike } from "./referral.js";
const BPS_DENOMINATOR = 10_000;

export const NAD = 1_000_000_000n;
export const MIN_PARAMETER_HALF_LIFE_MS = 60_000n;
export const MAX_PARAMETER_HALF_LIFE_MS = 12n * 60n * 60n * 1_000n;
/** Longest half-life a price EMA (price, directional, AMM center) may use. */
export const MAX_PRICE_EMA_HALF_LIFE_MS = 3n * 60n * 60n * 1_000n;
export const MAX_PARAMETER_FEE_BPS = 5_000;
export const MAX_CONCENTRATION_AMPLIFICATION_NAD = 2_000n * NAD;
export const MAX_FEE_COEFFICIENT_NAD = 100n * NAD;
export const MAX_VOLATILITY_ACCUMULATOR_NAD = 10n * NAD;
export const DEFAULT_HLP_FUNDING_BPS = 3_000;
export const MAX_DAILY_HLP_FUNDING_BPS = 5_000;
export const MAX_OUTFLOW_REFILL_BPS = 3_000;
export const MIN_CENTER_ADJUSTMENT_NAD = NAD / 1_000_000n;
export const MAX_CENTER_ADJUSTMENT_NAD = NAD / 10n;
export const MAX_LAUNCH_FEE_DURATION_SECONDS = 30n * 24n * 60n * 60n;
export const LAUNCH_FEE_DECAY_DISABLED = 0;
export const LAUNCH_FEE_DECAY_LINEAR = 1;
export const LAUNCH_FEE_DECAY_EXPONENTIAL = 2;
export const LAUNCH_RATE_LIMIT_ASSET_DISABLED = 0;
export const LAUNCH_RATE_LIMIT_ASSET_BASE = 1;
export const LAUNCH_RATE_LIMIT_ASSET_QUOTE = 2;

export const MAX_LAUNCH_MARKET_FEE_PERIODS = 64;
export const MIN_JUNIOR_INCOME_SHARE_BPS = 1_000;
export const MAX_JUNIOR_INCOME_SHARE_BPS = 9_000;
/** Operator parameter families, and the length of a market's revision list. */
export const PARAMETER_FAMILY_COUNT = 7;
export const JUNIOR_EXIT_REQUEST_FEE_BPS = 50;
export const LIQUIDATION_FEE_BPS = 300;
/** A proposal changes one to seven families, each at most once. */
export const MAX_PARAMETER_UPDATES_PER_PROPOSAL = PARAMETER_FAMILY_COUNT;

const U64_MAX = 0xffff_ffff_ffff_ffffn;
const U128_MAX = (1n << 128n) - 1n;

// `@coral-xyz/anchor` ships both a CommonJS and an ESM build, and they disagree
// about how `BN` is reachable: bundlers resolve the ESM build, which has no
// default export, while Node's CJS interop exposes `BN` only through `default`.
// Reading both keeps this module importable from a browser bundle and from Node.
type AnchorBNConstructor = new (value: string) => BN;
const anchorExports = anchorNamespace as unknown as {
  BN?: AnchorBNConstructor;
  default?: { BN?: AnchorBNConstructor };
};
const AnchorBN = (anchorExports.BN ?? anchorExports.default?.BN) as AnchorBNConstructor;

export interface FeeProfileInput {
  baseFeeBps: number;
  divergenceFeeShareCapBps: number;
  volatilityFeeShareCapBps: number;
  divergenceFeeCoefficientNad: IntegerLike;
  volatilityFeeCoefficientNad: IntegerLike;
  volatilityHalfLifeMs: IntegerLike;
  volatilityShockCapNad: IntegerLike;
  volatilityAccumulatorCapNad: IntegerLike;
  launchFeeStartBps?: number;
  launchFeeDurationSeconds?: IntegerLike;
  launchFeeDecayMode?: number;
  launchMarketPriceStepBps?: number;
  launchMarketNumberOfPeriods?: number;
  launchMarketReductionFactorBps?: number;
  launchRateLimitAsset?: number;
  launchRateLimitReferenceNad?: IntegerLike;
  launchRateLimitIncrementBps?: number;
  launchRateLimitMaxFeeBps?: number;
  launchRateLimitDurationSeconds?: IntegerLike;
}

export interface FeeProfile {
  baseFeeBps: number;
  divergenceFeeShareCapBps: number;
  volatilityFeeShareCapBps: number;
  divergenceFeeCoefficientNad: BN;
  volatilityFeeCoefficientNad: BN;
  volatilityHalfLifeMs: BN;
  volatilityShockCapNad: BN;
  volatilityAccumulatorCapNad: BN;
  /** Where two removed settings were; always zero. */
  reserved: number[];
  launchFeeStartBps: number;
  launchFeeDurationSeconds: BN;
  launchFeeDecayMode: number;
  launchMarketPriceStepBps: number;
  launchMarketNumberOfPeriods: number;
  launchMarketReductionFactorBps: number;
  launchRateLimitAsset: number;
  launchRateLimitReferenceNad: BN;
  launchRateLimitIncrementBps: number;
  launchRateLimitMaxFeeBps: number;
  launchRateLimitDurationSeconds: BN;
}

export interface IrmUpdateInput {
  lowerSignalNad: IntegerLike;
  upperSignalNad: IntegerLike;
  lowerUtilizationBps: number;
  upperUtilizationBps: number;
  halfLifeMs: IntegerLike;
}

export interface IrmUpdate {
  lowerSignalNad: BN;
  upperSignalNad: BN;
  lowerUtilizationBps: number;
  upperUtilizationBps: number;
  halfLifeMs: BN;
}

/** A complete market policy replacement. Each null field inherits its protocol default. */
export interface OperatorRiskOverrides {
  outflowCapBps: number | null;
  outflowRefillHours: number | null;
  floorRiseHours: number | null;
  floorFallHours: number | null;
  warmupHours: number | null;
  laneShareBps: number | null;
  hlpRefillHours: number | null;
}

export type ParameterUpdate =
  | { kind: "fee"; profile: FeeProfile }
  | {
      kind: "concentration";
      peakAmplificationNad: BN;
      coreHalfWidthBps: number;
      fadeWidthBps: number;
      rampDurationSlots: BN;
    }
  | { kind: "irm"; config: IrmUpdate }
  | {
      kind: "emaHalfLives";
      priceMs: BN;
      directionalPriceMs: BN;
      curveDepthMs: BN;
      centerPriceMs: BN;
    }

  | { kind: "riskLimits"; overrides: OperatorRiskOverrides; maxHlpFundingBps: number }
  | { kind: "dailyHlpFundingLimit"; maxDailyHlpFundingBps: number }
  | { kind: "outflowCap"; baseAmount: BN; quoteAmount: BN }
  | {
      kind: "centerController";
      adjustmentStepNad: BN;
    }
  | {
      kind: "tranche";
      juniorIncomeShareBps: number;
    };

export type ParameterFamilyName = ParameterUpdate["kind"];
export type ParameterFamilyCode = 0 | 1 | 2 | 3 | 4 | 5 | 6;

export interface ProposalMetadataV1 {
  version: number;
  title: string;
  descriptionUri: string;
  descriptionSha256: number[];
  descriptionLen: number;
}

export type ProposalMarkdown = string | Uint8Array;

export interface ProposalDescriptionUploadContext {
  readonly title: string;
  readonly contentType: "text/markdown; charset=utf-8";
}

export type ProposalDescriptionUploader = (
  exactMarkdownBytes: Uint8Array,
  context: ProposalDescriptionUploadContext
) => Promise<string | { uri: string }>;

export type ProposalFetch = (input: string | URL, init?: RequestInit) => Promise<Response>;
export type ProposalUriResolver = (uri: string) => string | URL | Promise<string | URL>;

export interface ProposalDescriptionFetchOptions {
  fetch?: ProposalFetch;
  resolveUri?: ProposalUriResolver;
  signal?: AbortSignal;
  ipfsGateway?: string;
  arweaveGateway?: string;
}

export interface VerifiedProposalDescription {
  verified: true;
  uri: string;
  markdown: string;
  bytes: Uint8Array;
}

export type ProposalDescriptionResult =
  | VerifiedProposalDescription
  | {
      verified: false;
      uri: string;
      warning: string;
      error: unknown;
    };

export interface CreateProposalMetadataInput extends ProposalDescriptionFetchOptions {
  title: string;
  markdown: ProposalMarkdown;
  descriptionUri: string;
}

export interface UploadProposalMetadataInput extends ProposalDescriptionFetchOptions {
  title: string;
  markdown: ProposalMarkdown;
  upload: ProposalDescriptionUploader;
}

export function feeParameterUpdate(input: FeeProfileInput): ParameterUpdate {
  assertBps(input.baseFeeBps, "baseFeeBps", MAX_PARAMETER_FEE_BPS);
  assertBps(
    input.divergenceFeeShareCapBps,
    "divergenceFeeShareCapBps",
    MAX_PARAMETER_FEE_BPS
  );
  assertBps(
    input.volatilityFeeShareCapBps,
    "volatilityFeeShareCapBps",
    MAX_PARAMETER_FEE_BPS
  );
  if (
    input.baseFeeBps +
      input.divergenceFeeShareCapBps +
      input.volatilityFeeShareCapBps >
    MAX_PARAMETER_FEE_BPS
  ) {
    throw new Error(`fee component caps must sum to at most ${MAX_PARAMETER_FEE_BPS} bps`);
  }

  const divergenceFeeCoefficientNad = toU64BigInt(
    input.divergenceFeeCoefficientNad,
    "divergenceFeeCoefficientNad"
  );
  const volatilityFeeCoefficientNad = toU64BigInt(
    input.volatilityFeeCoefficientNad,
    "volatilityFeeCoefficientNad"
  );
  const volatilityHalfLifeMs = assertRange(
    toU64BigInt(input.volatilityHalfLifeMs, "volatilityHalfLifeMs"),
    MIN_PARAMETER_HALF_LIFE_MS,
    MAX_PARAMETER_HALF_LIFE_MS,
    "volatilityHalfLifeMs"
  );
  const volatilityShockCapNad = toU64BigInt(
    input.volatilityShockCapNad,
    "volatilityShockCapNad"
  );
  const volatilityAccumulatorCapNad = toU64BigInt(
    input.volatilityAccumulatorCapNad,
    "volatilityAccumulatorCapNad"
  );
  assertRange(
    divergenceFeeCoefficientNad,
    0n,
    MAX_FEE_COEFFICIENT_NAD,
    "divergenceFeeCoefficientNad"
  );
  assertRange(
    volatilityFeeCoefficientNad,
    0n,
    MAX_FEE_COEFFICIENT_NAD,
    "volatilityFeeCoefficientNad"
  );
  const signalDisabled = volatilityShockCapNad === 0n && volatilityAccumulatorCapNad === 0n;
  const signalValid =
    volatilityShockCapNad > 0n &&
    volatilityShockCapNad <= volatilityAccumulatorCapNad &&
    volatilityAccumulatorCapNad <= MAX_VOLATILITY_ACCUMULATOR_NAD;
  if (!signalDisabled && !signalValid) {
    throw new Error(
      "volatility caps must both be zero, or shock > 0, shock <= accumulator, and accumulator <= 10 NAD"
    );
  }
  if (volatilityFeeCoefficientNad !== 0n && !signalValid) {
    throw new Error("a nonzero volatility fee coefficient requires an enabled volatility signal");
  }


  const launchFeeStartBps = input.launchFeeStartBps ?? 0;
  const launchFeeDurationSeconds = toU64BigInt(
    input.launchFeeDurationSeconds ?? 0,
    "launchFeeDurationSeconds"
  );
  const launchFeeDecayMode = input.launchFeeDecayMode ?? LAUNCH_FEE_DECAY_DISABLED;
  const launchMarketPriceStepBps = input.launchMarketPriceStepBps ?? 0;
  const launchMarketNumberOfPeriods = input.launchMarketNumberOfPeriods ?? 0;
  const launchMarketReductionFactorBps = input.launchMarketReductionFactorBps ?? 0;
  const marketScheduleDisabled =
    launchMarketPriceStepBps === 0 &&
    launchMarketNumberOfPeriods === 0 &&
    launchMarketReductionFactorBps === 0;
  const marketScheduleEnabled =
    launchMarketPriceStepBps > 0 &&
    launchMarketNumberOfPeriods > 0 &&
    launchMarketNumberOfPeriods <= MAX_LAUNCH_MARKET_FEE_PERIODS &&
    launchMarketReductionFactorBps > 0 &&
    launchMarketReductionFactorBps < BPS_DENOMINATOR;
  const launchFeeDisabled =
    launchFeeStartBps === 0 &&
    launchFeeDurationSeconds === 0n &&
    launchFeeDecayMode === LAUNCH_FEE_DECAY_DISABLED &&
    marketScheduleDisabled;
  if (
    !launchFeeDisabled &&
    (launchFeeStartBps <= input.baseFeeBps ||
      launchFeeStartBps > MAX_PARAMETER_FEE_BPS ||
      launchFeeDurationSeconds < 1n ||
      launchFeeDurationSeconds > MAX_LAUNCH_FEE_DURATION_SECONDS ||
      ![LAUNCH_FEE_DECAY_LINEAR, LAUNCH_FEE_DECAY_EXPONENTIAL].includes(
        launchFeeDecayMode
      ))
  ) {
    throw new Error("invalid launch fee start, duration, or decay mode");
  }
  if (!launchFeeDisabled && !marketScheduleDisabled && !marketScheduleEnabled) {
    throw new Error("invalid launch market-cap fee schedule");
  }

  if (
    !launchFeeDisabled &&
    launchFeeStartBps + input.divergenceFeeShareCapBps + input.volatilityFeeShareCapBps >
      MAX_PARAMETER_FEE_BPS
  ) {
    throw new Error(`launch fee component caps must sum to at most ${MAX_PARAMETER_FEE_BPS} bps`);
  }

  const launchRateLimitAsset =
    input.launchRateLimitAsset ?? LAUNCH_RATE_LIMIT_ASSET_DISABLED;
  const launchRateLimitReferenceNad = toU64BigInt(
    input.launchRateLimitReferenceNad ?? 0,
    "launchRateLimitReferenceNad"
  );
  const launchRateLimitIncrementBps = input.launchRateLimitIncrementBps ?? 0;
  const launchRateLimitMaxFeeBps = input.launchRateLimitMaxFeeBps ?? 0;
  const launchRateLimitDurationSeconds = toU64BigInt(
    input.launchRateLimitDurationSeconds ?? 0,
    "launchRateLimitDurationSeconds"
  );
  const rateLimitDisabled =
    launchRateLimitAsset === LAUNCH_RATE_LIMIT_ASSET_DISABLED &&
    launchRateLimitReferenceNad === 0n &&
    launchRateLimitIncrementBps === 0 &&
    launchRateLimitMaxFeeBps === 0 &&
    launchRateLimitDurationSeconds === 0n;
  const scheduledPeak = launchFeeDisabled ? input.baseFeeBps : launchFeeStartBps;
  if (
    !rateLimitDisabled &&
    (![LAUNCH_RATE_LIMIT_ASSET_BASE, LAUNCH_RATE_LIMIT_ASSET_QUOTE].includes(
      launchRateLimitAsset
    ) ||
      launchRateLimitReferenceNad === 0n ||
      launchRateLimitIncrementBps <= 0 ||
      launchRateLimitMaxFeeBps <= input.baseFeeBps ||
      launchRateLimitMaxFeeBps < scheduledPeak ||
      launchRateLimitDurationSeconds < 1n ||
      launchRateLimitDurationSeconds > MAX_LAUNCH_FEE_DURATION_SECONDS)
  ) {
    throw new Error("invalid launch buy-size limiter configuration");
  }
  if (!rateLimitDisabled) {
    assertBps(
      launchRateLimitIncrementBps,
      "launchRateLimitIncrementBps",
      MAX_PARAMETER_FEE_BPS,
      1
    );
    assertBps(
      launchRateLimitMaxFeeBps,
      "launchRateLimitMaxFeeBps",
      MAX_PARAMETER_FEE_BPS,
      1
    );
    if (
      launchRateLimitMaxFeeBps +
        input.divergenceFeeShareCapBps +
        input.volatilityFeeShareCapBps >
      MAX_PARAMETER_FEE_BPS
    ) {
      throw new Error(
        `rate-limit fee component caps must sum to at most ${MAX_PARAMETER_FEE_BPS} bps`
      );
    }
  }

  return {
    kind: "fee",
    profile: {
      baseFeeBps: input.baseFeeBps,
      divergenceFeeShareCapBps: input.divergenceFeeShareCapBps,
      volatilityFeeShareCapBps: input.volatilityFeeShareCapBps,
      divergenceFeeCoefficientNad: toBN(divergenceFeeCoefficientNad),
      volatilityFeeCoefficientNad: toBN(volatilityFeeCoefficientNad),
      volatilityHalfLifeMs: toBN(volatilityHalfLifeMs),
      volatilityShockCapNad: toBN(volatilityShockCapNad),
      volatilityAccumulatorCapNad: toBN(volatilityAccumulatorCapNad),
      reserved: [0, 0, 0],
      launchFeeStartBps,
      launchFeeDurationSeconds: toBN(launchFeeDurationSeconds),
      launchFeeDecayMode,
      launchMarketPriceStepBps,
      launchMarketNumberOfPeriods,
      launchMarketReductionFactorBps,
      launchRateLimitAsset,
      launchRateLimitReferenceNad: toBN(launchRateLimitReferenceNad),
      launchRateLimitIncrementBps,
      launchRateLimitMaxFeeBps,
      launchRateLimitDurationSeconds: toBN(launchRateLimitDurationSeconds),
    },
  };
}

/** Standard launch-token fee template: Base is the launch token, and the
 * buy-size limiter watches buys of it. */
export function standardLaunchFeeParameterUpdate(
  input: Omit<FeeProfileInput, "launchRateLimitAsset">
): ParameterUpdate {
  return feeParameterUpdate({
    ...input,
    launchRateLimitAsset: LAUNCH_RATE_LIMIT_ASSET_BASE,
  });
}

/** Build an atomic, protected concentration update. */
export function concentrationParameterUpdate(input: {
  peakAmplificationNad: IntegerLike;
  coreHalfWidthBps: number;
  fadeWidthBps: number;
  rampDurationSlots?: IntegerLike;
}): ParameterUpdate {
  const rampDurationSlots = toU64BigInt(input.rampDurationSlots ?? 432_000n, "rampDurationSlots");
  if (rampDurationSlots < 432_000n) throw new Error("concentration ramps require at least one protocol day");
  const peakAmplificationNad = toU64BigInt(input.peakAmplificationNad, "peakAmplificationNad");
  assertBps(input.coreHalfWidthBps, "coreHalfWidthBps", 0xffff);
  assertBps(input.fadeWidthBps, "fadeWidthBps", 0xffff);
  if (input.coreHalfWidthBps + input.fadeWidthBps > 0xffff) {
    throw new Error("coreHalfWidthBps + fadeWidthBps must fit in u16");
  }
  if (peakAmplificationNad === NAD) {
    if (input.coreHalfWidthBps !== 0 || input.fadeWidthBps !== 0) {
      throw new Error("CPMM concentration must use zero core and fade widths");
    }
  } else {
    if (peakAmplificationNad <= NAD || peakAmplificationNad > MAX_CONCENTRATION_AMPLIFICATION_NAD) {
      throw new Error("peakAmplificationNad is outside the amplification policy");
    }
    if (input.coreHalfWidthBps === 0) {
      throw new Error("concentrated curves require a nonzero coreHalfWidthBps");
    }
  }

  return {
    kind: "concentration",
    peakAmplificationNad: toBN(peakAmplificationNad),
    coreHalfWidthBps: input.coreHalfWidthBps,
    fadeWidthBps: input.fadeWidthBps,
    rampDurationSlots: toBN(rampDurationSlots),
  };
}

export const MINIMUM_BORROW_APR_NAD = NAD / 100n;
export const MIN_BORROW_HALF_LIFE_MS = 43_200_000n;
export const MAX_BORROW_HALF_LIFE_MS = 30n * 86_400_000n;
export function irmParameterUpdate(input: IrmUpdateInput): ParameterUpdate {
  assertBps(input.lowerUtilizationBps, "lowerUtilizationBps", 9_999);
  assertBps(input.upperUtilizationBps, "upperUtilizationBps", 9_999, 1);
  const lowerSignalNad = toU64BigInt(input.lowerSignalNad, "lowerSignalNad");
  const upperSignalNad = toU64BigInt(input.upperSignalNad, "upperSignalNad");
  const halfLifeMs = toU64BigInt(input.halfLifeMs, "halfLifeMs");
  if (lowerSignalNad === 0n || upperSignalNad <= lowerSignalNad) throw new Error("Invalid coverage target band");
  if (input.upperUtilizationBps <= input.lowerUtilizationBps) throw new Error("Invalid utilization target band");
  assertRange(halfLifeMs, MIN_BORROW_HALF_LIFE_MS, MAX_BORROW_HALF_LIFE_MS, "halfLifeMs");
  for (const field of Object.keys(input)) {
    if (!["lowerSignalNad", "upperSignalNad", "lowerUtilizationBps", "upperUtilizationBps", "halfLifeMs"].includes(field)) throw new Error(`Unknown IRM update field: ${field}`);
  }
  return { kind: "irm", config: { lowerSignalNad: toBN(lowerSignalNad), upperSignalNad: toBN(upperSignalNad),
    lowerUtilizationBps: input.lowerUtilizationBps, upperUtilizationBps: input.upperUtilizationBps,
    halfLifeMs: toBN(halfLifeMs) } };
}

export function emaHalfLivesParameterUpdate(input: {
  priceMs: IntegerLike;
  directionalPriceMs: IntegerLike;
  curveDepthMs: IntegerLike;
  centerPriceMs: IntegerLike;
}): ParameterUpdate {
  const normalize = (value: IntegerLike, label: string, max: bigint) =>
    toBN(assertRange(toU64BigInt(value, label), MIN_PARAMETER_HALF_LIFE_MS, max, label));
  return {
    kind: "emaHalfLives",
    priceMs: normalize(input.priceMs, "priceMs", MAX_PRICE_EMA_HALF_LIFE_MS),
    directionalPriceMs: normalize(input.directionalPriceMs, "directionalPriceMs", MAX_PRICE_EMA_HALF_LIFE_MS),
    curveDepthMs: normalize(input.curveDepthMs, "curveDepthMs", MAX_PARAMETER_HALF_LIFE_MS),
    centerPriceMs: normalize(input.centerPriceMs, "centerPriceMs", MAX_PRICE_EMA_HALF_LIFE_MS),
  };
}

/** Replace all seven overrides together. Omitted fields reset to defaults.
 * The funding percentage is required because zero disables new funding.
 * Hours are measured in protocol slots. */
export function riskLimitsParameterUpdate(input: {
  overrides?: Partial<OperatorRiskOverrides>;
  maxHlpFundingBps: number;
}): Extract<ParameterUpdate, { kind: "riskLimits" }> {
  const optional = (name: keyof OperatorRiskOverrides, low: number, high: number) => {
    const value = input.overrides?.[name];
    if (value == null) return null;
    if (!Number.isInteger(value) || value < low || value > high) {
      throw new Error(`${name} must be null or an integer from ${low} to ${high}`);
    }
    return value;
  };
  const overrides = {
    outflowCapBps: optional("outflowCapBps", 500, MAX_OUTFLOW_REFILL_BPS),
    outflowRefillHours: optional("outflowRefillHours", 6, 72),
    floorRiseHours: optional("floorRiseHours", 6, 72),
    floorFallHours: optional("floorFallHours", 1, 48),
    warmupHours: optional("warmupHours", 6, 72),
    laneShareBps: optional("laneShareBps", 5_000, 9_000),
    hlpRefillHours: optional("hlpRefillHours", 6, 72),
  };
  const { maxHlpFundingBps } = input;
  assertBps(maxHlpFundingBps, "maxHlpFundingBps", MAX_DAILY_HLP_FUNDING_BPS);
  if ((overrides.outflowCapBps ?? 1_000) * 24 > MAX_OUTFLOW_REFILL_BPS * (overrides.outflowRefillHours ?? 24)) {
    throw new Error("outflow refill exceeds 30% per protocol day");
  }
  if (maxHlpFundingBps * 24 > MAX_DAILY_HLP_FUNDING_BPS * (overrides.hlpRefillHours ?? 24)) {
    throw new Error("hLP refill exceeds 50% per protocol day");
  }
  return { kind: "riskLimits", overrides, maxHlpFundingBps };
}

/**
 * @deprecated Retained for older markets. The inventory-aware program ignores
 * this legacy value on admission. Cash and debt checks still apply.
 */
export function dailyHlpFundingLimitParameterUpdate(maxDailyHlpFundingBps: number): ParameterUpdate {
  assertBps(maxDailyHlpFundingBps, "maxDailyHlpFundingBps", MAX_DAILY_HLP_FUNDING_BPS);
  return { kind: "dailyHlpFundingLimit", maxDailyHlpFundingBps };
}

/** The operator's absolute outflow burst cap per side, in raw atoms; zero
 * means none. Raising it waits the operator notice. Shares the daily-limit
 * family. */
export function outflowCapParameterUpdate(input: {
  baseAmount: IntegerLike;
  quoteAmount: IntegerLike;
}): ParameterUpdate {
  return {
    kind: "outflowCap",
    baseAmount: toBN(toU64BigInt(input.baseAmount, "baseAmount")),
    quoteAmount: toBN(toU64BigInt(input.quoteAmount, "quoteAmount")),
  };
}

export function centerControllerParameterUpdate(input: { adjustmentStepNad: IntegerLike }): ParameterUpdate {
  const step = toU64BigInt(input.adjustmentStepNad, "adjustmentStepNad");
  assertRange(step, MIN_CENTER_ADJUSTMENT_NAD, MAX_CENTER_ADJUSTMENT_NAD, "adjustmentStepNad");
  return { kind: "centerController", adjustmentStepNad: toBN(step) };
}

export function trancheParameterUpdate(input: {
  juniorIncomeShareBps: number;
}): ParameterUpdate {
  assertBps(
    input.juniorIncomeShareBps,
    "juniorIncomeShareBps",
    MAX_JUNIOR_INCOME_SHARE_BPS,
    MIN_JUNIOR_INCOME_SHARE_BPS
  );
  for (const key of Object.keys(input)) {
    if (key !== "kind" && key !== "juniorIncomeShareBps") throw new Error(`Unknown tranche update field: ${key}`);
  }
  return { kind: "tranche", juniorIncomeShareBps: input.juniorIncomeShareBps };
}

export const parameterUpdate = {
  fee: feeParameterUpdate,
  concentration: concentrationParameterUpdate,
  irm: irmParameterUpdate,
  emaHalfLives: emaHalfLivesParameterUpdate,

  riskLimits: riskLimitsParameterUpdate,
  dailyHlpFundingLimit: dailyHlpFundingLimitParameterUpdate,
  outflowCap: outflowCapParameterUpdate,
  centerController: centerControllerParameterUpdate,
  tranche: trancheParameterUpdate,
} as const;

export function assertParameterUpdate(update: ParameterUpdate): void {
  switch (update.kind) {
    case "fee":
      feeParameterUpdate(update.profile);
      return;
    case "concentration":
      concentrationParameterUpdate(update);
      return;
    case "irm":
      irmParameterUpdate(update.config);
      return;
    case "emaHalfLives":
      emaHalfLivesParameterUpdate(update);
      return;

    case "riskLimits":
      riskLimitsParameterUpdate(update);
      return;
    case "dailyHlpFundingLimit":
      dailyHlpFundingLimitParameterUpdate(update.maxDailyHlpFundingBps);
      return;
    case "outflowCap":
      outflowCapParameterUpdate(update);
      return;
    case "centerController":
      centerControllerParameterUpdate(update);
      return;
    case "tranche":
      trancheParameterUpdate(update);
      return;
  }
}

export function parameterFamilyCode(update: ParameterUpdate): ParameterFamilyCode {
  switch (update.kind) {
    case "fee":
      return 0;
    case "concentration":
      return 1;
    case "irm":
      return 2;
    case "emaHalfLives":
      return 3;
    case "riskLimits":
    case "dailyHlpFundingLimit":
    case "outflowCap":
      return 4;
    case "centerController":
      return 5;
    case "tranche":
      return 6;
  }
}

/**
 * The one encoding a proposal accepts for a set of updates: one to seven,
 * each family at most once, in ascending family order. Throws on an empty
 * set or a repeated family.
 */
export function canonicalParameterUpdates(updates: readonly ParameterUpdate[]): ParameterUpdate[] {
  if (updates.length === 0) throw new Error("a proposal must change at least one parameter family");
  if (updates.length > MAX_PARAMETER_UPDATES_PER_PROPOSAL) {
    throw new Error(`a proposal changes at most ${MAX_PARAMETER_UPDATES_PER_PROPOSAL} parameter families`);
  }
  const sorted = [...updates].sort((left, right) => parameterFamilyCode(left) - parameterFamilyCode(right));
  for (let index = 1; index < sorted.length; index += 1) {
    if (parameterFamilyCode(sorted[index - 1]!) === parameterFamilyCode(sorted[index]!)) {
      const family = parameterFamilyCode(sorted[index]!) === 4
        ? `daily-limit (${sorted[index - 1]!.kind}, ${sorted[index]!.kind})`
        : sorted[index]!.kind;
      throw new Error(`a proposal changes the ${family} family more than once`);
    }
  }
  sorted.forEach(assertParameterUpdate);
  return sorted;
}

/** Convert the readable SDK union to Anchor's generated Rust-enum object. */
export function anchorParameterUpdate(update: ParameterUpdate): DuskDefinedInput<"marketParameterUpdate"> {
  assertParameterUpdate(update);
  switch (update.kind) {
    case "fee":
      // Fee is a Rust tuple variant, so its one field is keyed by tuple index.
      return { fee: { 0: update.profile } };
    case "concentration":
      return {
        concentration: {
          peakAmplificationNad: update.peakAmplificationNad,
          coreHalfWidthBps: update.coreHalfWidthBps,
          fadeWidthBps: update.fadeWidthBps,
          rampDurationSlots: update.rampDurationSlots,
        },
      };
    case "irm":
      return { irm: { 0: update.config } };
    case "emaHalfLives":
      return {
        emaHalfLives: {
          priceMs: update.priceMs,
          directionalPriceMs: update.directionalPriceMs,
          curveDepthMs: update.curveDepthMs,
          centerPriceMs: update.centerPriceMs,
        },
      };

    case "riskLimits": {
      const r = update.overrides;
      return {
        riskLimits: {
          maxHlpFundingBps: update.maxHlpFundingBps,
          overrides: {
            outflowCapBps: r.outflowCapBps ?? 0,
            outflowRefillHours: r.outflowRefillHours ?? 0,
            floorRiseHours: r.floorRiseHours ?? 0,
            floorFallHours: r.floorFallHours ?? 0,
            warmupHours: r.warmupHours ?? 0,
            laneShareBps: r.laneShareBps ?? 0,
            hlpRefillHours: r.hlpRefillHours ?? 0,
          },
        },
      };
    }
    case "dailyHlpFundingLimit":
      return { dailyHlpFundingLimit: { maxDailyHlpFundingBps: update.maxDailyHlpFundingBps } };
    case "outflowCap":
      return { outflowCap: { baseAmount: update.baseAmount, quoteAmount: update.quoteAmount } };
    case "centerController":
      return {
        centerController: {
          adjustmentStepNad: update.adjustmentStepNad,
        },
      };
    case "tranche":
      return {
        tranche: {
          juniorIncomeShareBps: update.juniorIncomeShareBps,
        },
      };
  }
}

/** Convert a decoded Anchor enum (including tuple-field objects) to the readable SDK union. */
export function parameterUpdateFromAnchor(value: unknown): ParameterUpdate {
  const update = objectValue(value, "market parameter update");
  if (update.fee !== undefined) {
    const profile = tupleField(update.fee, "fee");
    return feeParameterUpdate(objectValue(profile, "fee profile") as unknown as FeeProfileInput);
  }
  if (update.concentration !== undefined) {
    const fields = objectValue(update.concentration, "concentration update");
    return concentrationParameterUpdate({
      peakAmplificationNad: integerField(fields, "peakAmplificationNad"),
      coreHalfWidthBps: numberField(fields, "coreHalfWidthBps"),
      fadeWidthBps: numberField(fields, "fadeWidthBps"),
      rampDurationSlots: integerField(fields, "rampDurationSlots"),
    });
  }
  if (update.irm !== undefined) {
    const config = objectValue(tupleField(update.irm, "irm"), "IRM config");
    return irmParameterUpdate({
      lowerSignalNad: integerField(config, "lowerSignalNad"),
      upperSignalNad: integerField(config, "upperSignalNad"),
      lowerUtilizationBps: numberField(config, "lowerUtilizationBps"),
      upperUtilizationBps: numberField(config, "upperUtilizationBps"),
      halfLifeMs: integerField(config, "halfLifeMs"),
    });
  }
  if (update.emaHalfLives !== undefined) {
    const fields = objectValue(update.emaHalfLives, "EMA half-lives update");
    return emaHalfLivesParameterUpdate({
      priceMs: integerField(fields, "priceMs"),
      directionalPriceMs: integerField(fields, "directionalPriceMs"),
      curveDepthMs: integerField(fields, "curveDepthMs"),
      centerPriceMs: integerField(fields, "centerPriceMs"),
    });
  }

  if (update.riskLimits !== undefined) {
    const fields = objectValue(update.riskLimits, "risk limits");
    const r = objectValue(fields.overrides, "operator risk overrides");
    const read = (key: keyof OperatorRiskOverrides) => {
      const n = numberField(r, key);
      return n === 0 ? null : n;
    };
    return riskLimitsParameterUpdate({
      maxHlpFundingBps: numberField(fields, "maxHlpFundingBps"),
      overrides: {
        outflowCapBps: read("outflowCapBps"),
        outflowRefillHours: read("outflowRefillHours"),
        floorRiseHours: read("floorRiseHours"),
        floorFallHours: read("floorFallHours"),
        warmupHours: read("warmupHours"),
        laneShareBps: read("laneShareBps"),
        hlpRefillHours: read("hlpRefillHours"),
      },
    });
  }
  if (update.dailyHlpFundingLimit !== undefined) {
    const fields = objectValue(update.dailyHlpFundingLimit, "daily hLP funding-limit update");
    return dailyHlpFundingLimitParameterUpdate(numberField(fields, "maxDailyHlpFundingBps"));
  }
  if (update.outflowCap !== undefined) {
    const fields = objectValue(update.outflowCap, "outflow-cap update");
    return outflowCapParameterUpdate({
      baseAmount: integerField(fields, "baseAmount"),
      quoteAmount: integerField(fields, "quoteAmount"),
    });
  }
  if (update.centerController !== undefined) {
    const fields = objectValue(update.centerController, "center-controller update");
    return centerControllerParameterUpdate({
      adjustmentStepNad: integerField(fields, "adjustmentStepNad"),
    });
  }
  if (update.tranche !== undefined) {
    const fields = objectValue(update.tranche, "tranche update");
    return trancheParameterUpdate({
      juniorIncomeShareBps: numberField(fields, "juniorIncomeShareBps"),
    });
  }
  throw new Error("unknown market parameter update variant");
}

/** Create metadata from already-uploaded bytes, then retrieve and verify the URI. */
export async function createProposalMetadata(
  input: CreateProposalMetadataInput
): Promise<ProposalMetadataV1> {
  const bytes = markdownBytes(input.markdown);
  const metadata: ProposalMetadataV1 = {
    version: PROPOSAL_METADATA_VERSION,
    title: input.title,
    descriptionUri: input.descriptionUri,
    descriptionSha256: [...(await sha256(bytes))],
    descriptionLen: bytes.byteLength,
  };
  assertProposalMetadata(metadata);
  await fetchAndVerifyProposalDescription(metadata, input);
  return metadata;
}

/** Upload the exact Markdown bytes, fetch the returned URI, and verify length + SHA-256. */
export async function uploadProposalMetadata(
  input: UploadProposalMetadataInput
): Promise<ProposalMetadataV1> {
  assertProposalTitle(input.title);
  const bytes = markdownBytes(input.markdown);
  assertDescriptionLength(bytes.byteLength);
  const uploaded = await input.upload(bytes.slice(), {
    title: input.title,
    contentType: "text/markdown; charset=utf-8",
  });
  const descriptionUri = typeof uploaded === "string" ? uploaded : uploaded.uri;
  return createProposalMetadata({ ...input, descriptionUri, markdown: bytes });
}

export function assertProposalMetadata(metadata: ProposalMetadataV1): void {
  if (metadata.version !== PROPOSAL_METADATA_VERSION) {
    throw new Error(`proposal metadata version must be ${PROPOSAL_METADATA_VERSION}`);
  }
  assertProposalTitle(metadata.title);
  assertProposalUri(metadata.descriptionUri);
  assertDescriptionLength(metadata.descriptionLen);
  if (!Number.isInteger(metadata.descriptionLen)) {
    throw new Error("descriptionLen must be an integer byte length");
  }
  if (metadata.descriptionSha256.length !== 32) {
    throw new Error("descriptionSha256 must contain exactly 32 bytes");
  }
  for (const byte of metadata.descriptionSha256) {
    if (!Number.isInteger(byte) || byte < 0 || byte > 255) {
      throw new Error("descriptionSha256 must contain only bytes");
    }
  }
  if (metadata.descriptionSha256.every((byte) => byte === 0)) {
    throw new Error("descriptionSha256 must be nonzero");
  }
}

export function assertProposalTitle(title: string): void {
  const byteLength = new TextEncoder().encode(title).byteLength;
  if (
    byteLength < 1 ||
    byteLength > MAX_PROPOSAL_TITLE_BYTES ||
    title !== title.trim() ||
    /\p{Cc}/u.test(title)
  ) {
    throw new Error(
      `title must be trimmed, control-free UTF-8 occupying 1-${MAX_PROPOSAL_TITLE_BYTES} bytes`
    );
  }
}

export function assertProposalUri(uri: string): void {
  const ascii = /^[\x00-\x7f]*$/.test(uri);
  const validScheme = ["ipfs://", "ar://", "https://"].some(
    (prefix) => uri.startsWith(prefix) && uri.length > prefix.length
  );
  if (
    uri.length < 1 ||
    uri.length > MAX_PROPOSAL_DESCRIPTION_URI_BYTES ||
    !ascii ||
    /[\x00-\x20\x7f]/.test(uri) ||
    !validScheme
  ) {
    throw new Error(
      `description URI must be a whitespace-free ipfs://, ar://, or https:// URI of at most ${MAX_PROPOSAL_DESCRIPTION_URI_BYTES} ASCII bytes`
    );
  }
}

/** Fetch no unbounded body, verify the exact byte count/hash, then decode strict UTF-8. */
export async function fetchAndVerifyProposalDescription(
  metadata: ProposalMetadataV1,
  options: ProposalDescriptionFetchOptions = {}
): Promise<VerifiedProposalDescription> {
  assertProposalMetadata(metadata);
  const fetchImpl = options.fetch ?? globalThis.fetch?.bind(globalThis);
  if (!fetchImpl) throw new Error("fetch is unavailable; supply ProposalDescriptionFetchOptions.fetch");
  const resolved = options.resolveUri
    ? await options.resolveUri(metadata.descriptionUri)
    : resolveProposalDescriptionUri(metadata.descriptionUri, options);
  const response = await fetchImpl(resolved, {
    signal: options.signal,
    headers: {
      accept: "text/markdown, text/plain;q=0.9, application/octet-stream;q=0.8",
      range: `bytes=0-${metadata.descriptionLen - 1}`,
    },
  });
  if (!response.ok) {
    throw new Error(`proposal description fetch failed with HTTP ${response.status}`);
  }
  const bytes = await readExactBody(response, metadata.descriptionLen);
  const actualHash = await sha256(bytes);
  if (!equalBytes(actualHash, metadata.descriptionSha256)) {
    throw new Error("proposal description SHA-256 does not match its on-chain metadata");
  }
  let markdown: string;
  try {
    markdown = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new Error("verified proposal description is not valid UTF-8");
  }
  return { verified: true, uri: metadata.descriptionUri, markdown, bytes };
}

/** UI-friendly verification: failure is data, so callers can show title + typed diff. */
export async function tryFetchProposalDescription(
  metadata: ProposalMetadataV1,
  options: ProposalDescriptionFetchOptions = {}
): Promise<ProposalDescriptionResult> {
  try {
    return await fetchAndVerifyProposalDescription(metadata, options);
  } catch (error) {
    return {
      verified: false,
      uri: metadata.descriptionUri,
      warning: "Proposal rationale is unavailable or failed on-chain length/hash verification.",
      error,
    };
  }
}

export function resolveProposalDescriptionUri(
  uri: string,
  options: Pick<ProposalDescriptionFetchOptions, "ipfsGateway" | "arweaveGateway"> = {}
): string {
  assertProposalUri(uri);
  if (uri.startsWith("https://")) return uri;
  if (uri.startsWith("ipfs://")) {
    const payload = uri.slice("ipfs://".length).replace(/^ipfs\//, "");
    const gateway = (options.ipfsGateway ?? "https://ipfs.io/ipfs/").replace(/\/*$/, "/");
    return `${gateway}${payload}`;
  }
  const gateway = (options.arweaveGateway ?? "https://arweave.net/").replace(/\/*$/, "/");
  return `${gateway}${uri.slice("ar://".length)}`;
}

/** Reproduce the immutable on-chain proposal digest over canonical Borsh bytes. */
export function integerBN(value: IntegerLike, label = "value"): BN {
  return toBN(toU64BigInt(value, label));
}

/** `integerBN` for u128 arguments such as prices at `PRICE_SCALE`. */
export function integerU128BN(value: IntegerLike, label = "value"): BN {
  return toBN(toUnsignedBigInt(value, label, U128_MAX, "unsigned 128-bit"));
}

function markdownBytes(markdown: ProposalMarkdown): Uint8Array {
  const bytes = typeof markdown === "string" ? new TextEncoder().encode(markdown) : markdown.slice();
  assertDescriptionLength(bytes.byteLength);
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new Error("proposal Markdown must contain valid UTF-8 bytes");
  }
  return bytes;
}

function assertDescriptionLength(length: number): void {
  if (!Number.isInteger(length) || length < 1 || length > MAX_PROPOSAL_DESCRIPTION_BYTES) {
    throw new Error(`proposal Markdown must occupy 1-${MAX_PROPOSAL_DESCRIPTION_BYTES} bytes`);
  }
}

function objectValue(value: unknown, label: string): Record<string, unknown> {
  if (value === null || typeof value !== "object") throw new Error(`${label} must be an object`);
  return value as Record<string, unknown>;
}

function tupleField(value: unknown, label: string): unknown {
  const tuple = objectValue(value, `${label} tuple`);
  if (!("0" in tuple)) throw new Error(`${label} tuple is missing field 0`);
  return tuple["0"];
}

function integerField(value: Record<string, unknown>, field: string): IntegerLike {
  const candidate = value[field];
  if (
    typeof candidate !== "bigint" &&
    typeof candidate !== "number" &&
    typeof candidate !== "string" &&
    (candidate === null || typeof candidate !== "object" || !("toString" in candidate))
  ) {
    throw new Error(`${field} is missing or is not integer-like`);
  }
  return candidate as IntegerLike;
}

function numberField(value: Record<string, unknown>, field: string): number {
  const candidate = value[field];
  if (typeof candidate !== "number") throw new Error(`${field} is missing or is not a number`);
  return candidate;
}

function assertBps(value: number, label: string, max: number, min = 0): void {
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new Error(`${label} must be an integer from ${min} to ${max} bps`);
  }
}

function assertRange(value: bigint, min: bigint, max: bigint, label: string): bigint {
  if (value < min || value > max) {
    throw new Error(`${label} must be between ${min} and ${max}`);
  }
  return value;
}

function toU64BigInt(value: IntegerLike, label: string): bigint {
  return toUnsignedBigInt(value, label, U64_MAX, "unsigned 64-bit");
}

function toUnsignedBigInt(value: IntegerLike, label: string, max: bigint, width: string): bigint {
  if (typeof value === "number" && !Number.isSafeInteger(value)) {
    throw new Error(`${label} must be a safe integer when supplied as a number`);
  }
  let normalized: bigint;
  try {
    normalized = BigInt(value.toString());
  } catch {
    throw new Error(`${label} must be an ${width} integer`);
  }
  if (normalized < 0n || normalized > max) {
    throw new Error(`${label} must be an ${width} integer`);
  }
  return normalized;
}

export function toBN(value: bigint): BN {
  return new AnchorBN(value.toString());
}

function equalBytes(left: Uint8Array | readonly number[], right: Uint8Array | readonly number[]): boolean {
  if (left.length !== right.length) return false;
  let difference = 0;
  for (let index = 0; index < left.length; index += 1) {
    difference |= left[index]! ^ right[index]!;
  }
  return difference === 0;
}

async function readExactBody(response: Response, expectedLength: number): Promise<Uint8Array> {
  const contentRange = response.headers.get("content-range");
  if (response.status === 206) {
    const match = /^bytes\s+(\d+)-(\d+)\/(\d+|\*)$/i.exec(contentRange ?? "");
    if (!match) throw new Error("partial proposal response is missing a valid Content-Range");
    const start = Number(match[1]);
    const end = Number(match[2]);
    const total = match[3] === "*" ? null : Number(match[3]);
    if (start !== 0 || end + 1 !== expectedLength || total !== expectedLength) {
      throw new Error("proposal description response does not have the exact on-chain byte length");
    }
  } else {
    const contentLength = response.headers.get("content-length");
    const contentEncoding = response.headers.get("content-encoding");
    if (contentLength !== null && !contentEncoding && Number(contentLength) !== expectedLength) {
      throw new Error("proposal description Content-Length does not match on-chain metadata");
    }
  }

  if (!response.body) {
    const bytes = new Uint8Array(await response.arrayBuffer());
    if (bytes.byteLength !== expectedLength) {
      throw new Error("proposal description byte length does not match on-chain metadata");
    }
    return bytes;
  }

  const output = new Uint8Array(expectedLength);
  const reader = response.body.getReader();
  let offset = 0;
  while (true) {
    const { value, done } = await reader.read();
    if (done) break;
    if (!value) continue;
    if (offset + value.byteLength > expectedLength) {
      await reader.cancel();
      throw new Error("proposal description exceeds its on-chain byte length");
    }
    output.set(value, offset);
    offset += value.byteLength;
  }
  if (offset !== expectedLength) {
    throw new Error("proposal description byte length does not match on-chain metadata");
  }
  return output;
}
