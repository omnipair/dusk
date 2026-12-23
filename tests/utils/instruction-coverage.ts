/**
 * Instruction smoke coverage tracking for LiteSVM tests.
 * Tracks which program instructions are exercised at least once.
 */

import { createHash } from "crypto";
import { PublicKey, Transaction, VersionedTransaction } from "@solana/web3.js";

type InstructionId = string;

const DUSK_PROGRAM_ID = new PublicKey(
  "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
);

export const REQUIRED_SWAP_COMPUTE_SCENARIOS = [
  "cpmm_same_slot",
  "cpmm_advanced_slot",
  "cpmm_active_debt",
  "concentrated_centered",
  "concentrated_transition",
  "concentrated_tail",
  "dynamic_fee_divergence_stress",
  "dynamic_fee_volatility_stress",
  "retained_surcharge",
  "controller_due_recenter",
  "deep_recenter",
  "deep_recenter_hlp",
  "concentrated_hlp_active",
  "concentrated_hlp_funding_interest",
  "joint_shock_hlp_same_slot",
  "joint_shock_hlp_one_day",
  "hlp_active",
  "token_2022_swap",
  "public_interest_hlp_cpmm",
  "public_interest_hlp_concentrated",
  "hlp_cash_carry",
] as const;

export type SwapComputeScenario = (typeof REQUIRED_SWAP_COMPUTE_SCENARIOS)[number];

/**
 * Deterministic scenarios at realistic prices, each measuring the one
 * top-level Dusk instruction named here: a SOL/USDC-like 9/6-decimal market
 * at a price of 150 (CPMM swap, concentrated swap, quote-debt openLeverage)
 * and an ETH/USDC-like 18/6-decimal CPMM swap at 3,000. Prices above about
 * 18 take u128 paths that the price-2 fixtures above never reach. The
 * `dynamic_fees_hlp` pair runs the first mainnet market's settings.
 */
export const PRICED_COMPUTE_SCENARIOS = {
  cpmm_sol_usdc_150: "swap",
  concentrated_sol_usdc_150: "swap",
  open_leverage_sol_usdc_150: "openLeverage",
  cpmm_eth_usdc_18_6_decimals: "swap",
  swap_dynamic_fees_hlp: "swap",
  open_leverage_dynamic_fees_hlp: "openLeverage",
} as const;

export type PricedComputeScenario = keyof typeof PRICED_COMPUTE_SCENARIOS;

/**
 * Trades that take a depth refill step, each measuring the one top-level
 * Dusk instruction named here. Both markets are 4x concentrated with a base
 * hLP vault whose paid funding left base inventory unpriced, and collect
 * every fee in base, so each trade's fee funds a step; the tests assert the
 * step moved the remainder. `concentrated_hlp` is a native market,
 * `oracle_hlp` an oracle-guided one.
 */
export const DEPTH_REFILL_COMPUTE_SCENARIOS = {
  refill_spot_concentrated_hlp: "swap",
  refill_open_leverage_concentrated_hlp: "openLeverage",
  refill_increase_leverage_concentrated_hlp: "increaseLeverage",
  refill_decrease_leverage_concentrated_hlp: "decreaseLeverage",
  refill_partial_close_concentrated_hlp: "closeLeverage",
  refill_full_close_concentrated_hlp: "closeLeverage",
  refill_spot_oracle_hlp: "swap",
  refill_open_leverage_oracle_hlp: "openLeverage",
  refill_increase_leverage_oracle_hlp: "increaseLeverage",
  refill_decrease_leverage_oracle_hlp: "decreaseLeverage",
  refill_partial_close_oracle_hlp: "closeLeverage",
  refill_full_close_oracle_hlp: "closeLeverage",
} as const;

export type DepthRefillComputeScenario = keyof typeof DEPTH_REFILL_COMPUTE_SCENARIOS;
type ComputeScenario = SwapComputeScenario | PricedComputeScenario | DepthRefillComputeScenario;
const ALL_COMPUTE_SCENARIOS: readonly ComputeScenario[] = [
  ...REQUIRED_SWAP_COMPUTE_SCENARIOS,
  ...(Object.keys(PRICED_COMPUTE_SCENARIOS) as PricedComputeScenario[]),
  ...(Object.keys(DEPTH_REFILL_COMPUTE_SCENARIOS) as DepthRefillComputeScenario[]),
];

/**
 * Scenarios measured and printed before their first baseline exists. A
 * missing baseline for these does not fail a complete-baseline run. Once a
 * fully successful CI run prints its candidate, add that line to
 * COMPUTE_SCENARIO_BASELINES and remove the name here.
 */
const PENDING_BASELINE_SCENARIOS: readonly ComputeScenario[] = [];

type ComputeScenarioBaseline = {
  measuredMaximum: bigint;
  ceiling: bigint;
};

type ComputeScenarioDetail = {
  count: number;
  total: bigint;
  max: bigint;
};

type MeasuredSwapTransaction = {
  transaction: Transaction | VersionedTransaction;
  computeUnits: bigint;
};

/**
 * The ordinary legacy-SPL path is an architectural acceptance rule, not a
 * measured-regression allowance. It must remain strictly below 100k CU.
 *
 * The remaining baselines are populated only from a clean, fully successful
 * deterministic LiteSVM run of the finished SBF binary. Their ceilings are
 * exactly ceil(measured maximum * 1.10). Keeping the values together makes a
 * baseline update reviewable instead of silently blessing the current run.
 */
export const ORDINARY_SWAP_COMPUTE_UNIT_LIMIT = 100_000n;

/** Regression margin of every scenario ceiling over its measured maximum. */
const COMPUTE_CEILING_MARGIN_PERCENT = 10n;

function computeCeiling(measuredMaximum: bigint): bigint {
  return (measuredMaximum * (100n + COMPUTE_CEILING_MARGIN_PERCENT) + 99n) / 100n;
}

const COMPUTE_SCENARIO_BASELINES: Partial<
  Record<ComputeScenario, ComputeScenarioBaseline>
> = {
  cpmm_same_slot: { measuredMaximum: 98_864n, ceiling: 108_751n },
  cpmm_advanced_slot: { measuredMaximum: 124_093n, ceiling: 136_503n },
  cpmm_active_debt: { measuredMaximum: 147_863n, ceiling: 162_650n },
  concentrated_centered: { measuredMaximum: 132_607n, ceiling: 145_868n },
  concentrated_transition: { measuredMaximum: 134_161n, ceiling: 147_578n },
  concentrated_tail: { measuredMaximum: 132_740n, ceiling: 146_014n },
  dynamic_fee_divergence_stress: { measuredMaximum: 110_922n, ceiling: 122_015n },
  dynamic_fee_volatility_stress: { measuredMaximum: 131_673n, ceiling: 144_841n },
  retained_surcharge: { measuredMaximum: 137_371n, ceiling: 151_109n },
  controller_due_recenter: { measuredMaximum: 237_839n, ceiling: 261_623n },
  deep_recenter: { measuredMaximum: 383_467n, ceiling: 421_814n },
  deep_recenter_hlp: { measuredMaximum: 711_625n, ceiling: 782_788n },
  concentrated_hlp_active: { measuredMaximum: 389_119n, ceiling: 428_031n },
  concentrated_hlp_funding_interest: { measuredMaximum: 389_119n, ceiling: 428_031n },
  joint_shock_hlp_same_slot: { measuredMaximum: 191_882n, ceiling: 211_071n },
  joint_shock_hlp_one_day: { measuredMaximum: 408_405n, ceiling: 449_246n },
  hlp_active: { measuredMaximum: 143_396n, ceiling: 157_736n },
  token_2022_swap: { measuredMaximum: 111_511n, ceiling: 122_663n },
  public_interest_hlp_cpmm: { measuredMaximum: 225_616n, ceiling: 248_178n },
  public_interest_hlp_concentrated: { measuredMaximum: 359_813n, ceiling: 395_795n },
  hlp_cash_carry: { measuredMaximum: 394_426n, ceiling: 433_869n },
  cpmm_sol_usdc_150: { measuredMaximum: 123_043n, ceiling: 135_348n },
  concentrated_sol_usdc_150: { measuredMaximum: 158_069n, ceiling: 173_876n },
  open_leverage_sol_usdc_150: { measuredMaximum: 232_892n, ceiling: 256_182n },
  cpmm_eth_usdc_18_6_decimals: { measuredMaximum: 127_397n, ceiling: 140_137n },
  swap_dynamic_fees_hlp: { measuredMaximum: 352_604n, ceiling: 387_865n },
  open_leverage_dynamic_fees_hlp: { measuredMaximum: 586_972n, ceiling: 645_670n },
  refill_spot_concentrated_hlp: { measuredMaximum: 264_631n, ceiling: 291_095n },
  refill_open_leverage_concentrated_hlp: { measuredMaximum: 447_140n, ceiling: 491_854n },
  refill_increase_leverage_concentrated_hlp: { measuredMaximum: 458_688n, ceiling: 504_557n },
  refill_decrease_leverage_concentrated_hlp: { measuredMaximum: 508_809n, ceiling: 559_690n },
  refill_partial_close_concentrated_hlp: { measuredMaximum: 420_591n, ceiling: 462_651n },
  refill_full_close_concentrated_hlp: { measuredMaximum: 358_009n, ceiling: 393_810n },
  refill_spot_oracle_hlp: { measuredMaximum: 575_550n, ceiling: 633_105n },
  refill_open_leverage_oracle_hlp: { measuredMaximum: 777_462n, ceiling: 855_209n },
  refill_increase_leverage_oracle_hlp: { measuredMaximum: 904_103n, ceiling: 994_514n },
  refill_decrease_leverage_oracle_hlp: { measuredMaximum: 1_109_895n, ceiling: 1_220_885n },
  refill_partial_close_oracle_hlp: { measuredMaximum: 754_998n, ceiling: 830_498n },
  refill_full_close_oracle_hlp: { measuredMaximum: 610_900n, ceiling: 671_990n },
};

Object.entries(COMPUTE_SCENARIO_BASELINES).forEach(([scenario, baseline]) => {
  const exactCeiling = computeCeiling(baseline.measuredMaximum);
  if (baseline.ceiling !== exactCeiling) {
    throw new Error(
      `${scenario} CU ceiling must be its measured maximum + ${COMPUTE_CEILING_MARGIN_PERCENT}%, rounded up: expected ${exactCeiling}, got ${baseline.ceiling}`
    );
  }
});

const testedInstructions = new Set<InstructionId>();
const instructionDetails = new Map<InstructionId, { count: number; tests: string[] }>();
const computeUnitDetails = new Map<
  InstructionId,
  { count: number; total: bigint; max: bigint }
>();
const computeScenarioDetails = new Map<ComputeScenario, ComputeScenarioDetail>();
let externalTransferHookCompute: ComputeScenarioDetail | undefined;
let measuredTransactionCount = 0;
let measuredTransactionTotal = 0n;
let measuredTransactionMax = 0n;
let lastPrintedReportSignature: string | undefined;

export const LITESVM_COMPUTE_UNIT_LIMIT = BigInt(
  // Keep a 45k-CU repository release guard below Solana's 1.4M transaction
  // ceiling. Protection execution after interest accrual is the measured
  // high-water mark; bounded wide-domain u128 fee paths are gated separately.
  process.env.DUSK_TEST_COMPUTE_UNIT_LIMIT ?? "1355000"
);

const DUSK_INSTRUCTIONS = [
  "initFutarchyAuthority",
  "updateFutarchyAuthority",
  "updateProtocolRevenue",
  "updateRevenueRecipients",
  "updateProtocolAuctionConfig",
  "updateProtocolAuctionRecipients",
  "configureProtocolAuction",
  "setGlobalReduceOnly",
  "configureOutflowBreaker",
  "configureReferralPartner",
  "initializeReferralAccrual",
  "setReferralRecipient",
  "claimReferralInterest",
  "settleProtocolAuction",
  "initializeMarket",
  "initializeYieldAccounts",
  "initializeLpTransferHook",
  "initializeJunior",
  "convertTranche",
  "fundJuniorSeed",
  "compoundJuniorSeed",
  "burnRetiredJunior",
  "rotateHlpCohort",
  "burnRetiredHlpReceipt",
  "setMarketReduceOnly",
  "lowerOutflowCap",
  "announceOperatorChange",
  "removeMarketManager",
  "executeOperatorChange",
  "resolveOperatorChange",
  "initializeOperatorRevenue",
  "claimOperatorRevenue",
  "addLiquidity",
  "openLiquidityGates",
  "removeLiquidity",
  "setYieldRecipient",
  "setHarvestAuthority",
  "previewHlpFlash",
  "beginHlpFlash",
  "settleHlpFlash",
  "harvest",
  "swap",
  "closeInsolventHlp",
  "depositCollateral",
  "donateCollateral",
  "withdrawAllCollateral",
  "withdrawRepaidLeverage",
  "withdrawParkedPayout",
  "withdrawCollateral",
  "borrow",
  "repay",
  "openLeverage",
  "closeLeverage",
  "delegatedCloseLeverage",
  "increaseLeverage",
  "decreaseLeverage",
  "addLeverageMargin",
  "repayLeverage",
  "beginFlashLiquidation",
  "settleFlashLiquidation",
  "previewFlashLiquidation",
  "previewFlashAmmLiquidation",
  "previewLiquidationHealth",
  "emergencyLiquidation",
  "previewEmergencyLiquidation",
  "createLeverageDelegation",
  "updateLeverageDelegation",
  "closeLeverageDelegation",
  "previewMarket",
  "previewOutflow",
  "previewHlpOrderTrigger",
  "previewHlpDepositCapacity",
  "previewAddLiquidity",
  "previewSwap",
  "previewBorrowCapacity",
  "previewBorrowPosition",
  "previewBorrowPositionCapacity",
  "depositSingleSided",
  "withdrawSingleSided",
];

const ALL_INSTRUCTIONS = DUSK_INSTRUCTIONS;

function anchorInstructionDiscriminator(instructionName: string): string {
  const snakeCase = instructionName.replace(
    /[A-Z]/g,
    (letter) => `_${letter.toLowerCase()}`
  );
  return createHash("sha256")
    .update(`global:${snakeCase}`)
    .digest()
    .subarray(0, 8)
    .toString("hex");
}

const INSTRUCTION_BY_DISCRIMINATOR = new Map(
  ALL_INSTRUCTIONS.map((instructionName) => [
    anchorInstructionDiscriminator(instructionName),
    instructionName,
  ])
);

function instructionLabel(id: InstructionId): string {
  return id;
}

function track(instructionName: string, testName?: string) {
  const id = instructionName;
  testedInstructions.add(id);

  const detail = instructionDetails.get(id) || { count: 0, tests: [] };
  detail.count++;
  if (testName && !detail.tests.includes(testName)) {
    detail.tests.push(testName);
  }
  instructionDetails.set(id, detail);

  console.log(`  ✓ Tested: ${instructionLabel(id)}`);
}

function coverageDataFor(instructions: InstructionId[]) {
  const coveredInstructions = instructions.filter((ix) => testedInstructions.has(ix));
  const untestedInstructions = instructions.filter((ix) => !testedInstructions.has(ix));
  const covered = coveredInstructions.length;
  const total = instructions.length;
  const percentage = total === 0 ? "100.00" : ((covered / total) * 100).toFixed(2);

  return {
    covered,
    total,
    percentage,
    testedInstructions: coveredInstructions,
    untestedInstructions,
  };
}

function reportSignature(): string {
  return Array.from(testedInstructions).sort().join("|");
}

function printCoverageSection(title: string, instructions: InstructionId[]) {
  const data = coverageDataFor(instructions);
  const untestedInstructions = data.untestedInstructions;

  console.log(`\n${title}`);
  console.log(
    `Instructions Exercised: ${data.covered}/${data.total} (${data.percentage}%)\n`
  );

  data.testedInstructions.forEach((ix) => {
    const detail = instructionDetails.get(ix);
    const testCount = detail?.tests.length || 0;
    console.log(`  ✓ ${instructionLabel(ix).padEnd(28)} [${testCount} test(s)]`);
    if (detail?.tests.length) {
      detail.tests.forEach((test) => {
        console.log(`    └─ ${test}`);
      });
    }
  });

  if (untestedInstructions.length > 0) {
    console.log(`\nUnexercised Instructions: ${untestedInstructions.length}/${data.total}\n`);
    untestedInstructions.forEach((ix) => {
      console.log(`  ✗ ${instructionLabel(ix)}`);
    });
  }

}

/**
 * Track that an instruction was tested
 * @param instructionName Name of the instruction tested
 * @param testName Name of the test that used it
 */
export function trackInstruction(instructionName: string, testName?: string) {
  track(instructionName, testName);
}

/**
 * Track that a Dusk instruction was tested.
 */
export function trackV2Instruction(instructionName: string, testName?: string) {
  track(instructionName, testName);
}

/**
 * Attribute LiteSVM's measured transaction cost to every top-level Dusk
 * instruction in the transaction. The suite's configured runtime limit
 * remains the hard assertion; this telemetry makes actual headroom visible.
 */
export function recordTransactionComputeUnits(
  transaction: Transaction | VersionedTransaction,
  computeUnits: bigint
) {
  measuredTransactionCount++;
  measuredTransactionTotal += computeUnits;
  measuredTransactionMax =
    computeUnits > measuredTransactionMax ? computeUnits : measuredTransactionMax;

  const matched = new Set(topLevelDuskInstructions(transaction));

  matched.forEach((instructionName) => {
    const detail = computeUnitDetails.get(instructionName) || {
      count: 0,
      total: 0n,
      max: 0n,
    };
    detail.count++;
    detail.total += computeUnits;
    detail.max = computeUnits > detail.max ? computeUnits : detail.max;
    computeUnitDetails.set(instructionName, detail);
  });
}

/**
 * Attribute one explicitly returned successful LiteSVM transaction to a
 * deterministic swap-path scenario and enforce its checked-in CI guard in
 * release mode. Development runs emit candidates without blessing or being
 * blocked by the previous finished-binary baseline.
 */
export function recordSwapComputeScenario(
  scenario: SwapComputeScenario,
  measurement: MeasuredSwapTransaction
) {
  recordComputeScenario(scenario, "swap", measurement);
}

/** Attribute one successful transaction to a priced scenario. Its ceiling is
 * enforced like the swap scenarios' once a baseline exists. */
export function recordPricedComputeScenario(
  scenario: PricedComputeScenario,
  measurement: MeasuredSwapTransaction
) {
  recordComputeScenario(scenario, PRICED_COMPUTE_SCENARIOS[scenario], measurement);
}

/** Attribute one successful transaction that took a depth refill step. Its
 * ceiling is enforced like the swap scenarios' once a baseline exists. */
export function recordDepthRefillComputeScenario(
  scenario: DepthRefillComputeScenario,
  measurement: MeasuredSwapTransaction
) {
  recordComputeScenario(scenario, DEPTH_REFILL_COMPUTE_SCENARIOS[scenario], measurement);
}

function recordComputeScenario(
  scenario: ComputeScenario,
  instruction: InstructionId,
  measurement: MeasuredSwapTransaction
) {
  const duskInstructions = topLevelDuskInstructions(measurement.transaction);
  if (duskInstructions.length !== 1 || duskInstructions[0] !== instruction) {
    throw new Error(
      `${scenario} must measure exactly one top-level Dusk ${instruction}; found ${duskInstructions.join(", ") || "none"}`
    );
  }
  const { computeUnits } = measurement;

  const detail = computeScenarioDetails.get(scenario) ?? {
    count: 0,
    total: 0n,
    max: 0n,
  };
  detail.count++;
  detail.total += computeUnits;
  detail.max = computeUnits > detail.max ? computeUnits : detail.max;
  computeScenarioDetails.set(scenario, detail);

  if (
    scenario === "cpmm_same_slot" &&
    computeUnits >= ORDINARY_SWAP_COMPUTE_UNIT_LIMIT
  ) {
    throw new Error(
      `${scenario} consumed ${computeUnits.toLocaleString()} CU; ordinary legacy-SPL swaps must remain below ${ORDINARY_SWAP_COMPUTE_UNIT_LIMIT.toLocaleString()} CU`
    );
  }

  const baseline = COMPUTE_SCENARIO_BASELINES[scenario];
  if (
    process.env.DUSK_REQUIRE_COMPLETE_CU_BASELINE === "1" &&
    baseline &&
    computeUnits > baseline.ceiling
  ) {
    throw new Error(
      `${scenario} consumed ${computeUnits.toLocaleString()} CU; checked-in ceiling is ${baseline.ceiling.toLocaleString()} CU (measured maximum ${baseline.measuredMaximum.toLocaleString()} CU + ${COMPUTE_CEILING_MARGIN_PERCENT}%)`
    );
  }
}

function topLevelDuskInstructions(
  transaction: Transaction | VersionedTransaction
): InstructionId[] {
  const instructionData = transaction instanceof Transaction
    ? transaction.instructions
        .filter((instruction) => instruction.programId.equals(DUSK_PROGRAM_ID))
        .map((instruction) => instruction.data)
    : transaction.message.compiledInstructions.flatMap((instruction) => {
        const programId = transaction.message.staticAccountKeys[instruction.programIdIndex];
        return programId?.equals(DUSK_PROGRAM_ID) ? [instruction.data] : [];
      });
  return instructionData.flatMap((data) => {
    if (data.length < 8) {
      return [];
    }
    const discriminator = Buffer.from(data).subarray(0, 8).toString("hex");
    const instructionName = INSTRUCTION_BY_DISCRIMINATOR.get(discriminator);
    return instructionName ? [instructionName] : [];
  });
}

/** Record the full Token-2022 + hook transaction separately from swap CU. */
export function recordExternalTransferHookComputeUnits(computeUnits: bigint | undefined) {
  if (computeUnits === undefined) {
    throw new Error("LiteSVM did not expose compute units for the transfer-hook transaction");
  }
  const detail = externalTransferHookCompute ?? { count: 0, total: 0n, max: 0n };
  detail.count++;
  detail.total += computeUnits;
  detail.max = computeUnits > detail.max ? computeUnits : detail.max;
  externalTransferHookCompute = detail;
}

export function assertRequiredSwapComputeScenarios() {
  const unmeasuredInstructions = ALL_INSTRUCTIONS.filter(
    (instruction) => !computeUnitDetails.has(instruction)
  );
  if (unmeasuredInstructions.length > 0) {
    throw new Error(
      `Missing successful CU measurements for Dusk instructions: ${unmeasuredInstructions.join(", ")}`
    );
  }

  const missing = ALL_COMPUTE_SCENARIOS.filter(
    (scenario) => !computeScenarioDetails.has(scenario)
  );
  if (missing.length > 0) {
    throw new Error(`Missing deterministic CU scenarios: ${missing.join(", ")}`);
  }

  const missingBaselines = ALL_COMPUTE_SCENARIOS.filter(
    (scenario) =>
      COMPUTE_SCENARIO_BASELINES[scenario] === undefined &&
      !PENDING_BASELINE_SCENARIOS.includes(scenario)
  );
  if (
    process.env.DUSK_REQUIRE_COMPLETE_CU_BASELINE === "1" &&
    missingBaselines.length > 0
  ) {
    throw new Error(
      `Missing finished-binary CU baselines: ${missingBaselines.join(", ")}. Populate only from a fully successful deterministic LiteSVM run.`
    );
  }
  if (!externalTransferHookCompute) {
    throw new Error(
      "Missing external Token-2022 transfer-hook transaction CU measurement"
    );
  }
}

function printComputeScenarioReport() {
  console.log("\nDeterministic Swap-Path Compute Scenarios");
  ALL_COMPUTE_SCENARIOS.forEach((scenario) => {
    const detail = computeScenarioDetails.get(scenario);
    const baseline = COMPUTE_SCENARIO_BASELINES[scenario];
    if (!detail) {
      console.log(`  ✗ ${scenario.padEnd(32)} not measured`);
      return;
    }
    const average = detail.total / BigInt(detail.count);
    const guard =
      scenario === "cpmm_same_slot"
        ? `< ${ORDINARY_SWAP_COMPUTE_UNIT_LIMIT.toLocaleString()}`
        : process.env.DUSK_REQUIRE_COMPLETE_CU_BASELINE === "1" && baseline
          ? `≤ ${baseline.ceiling.toLocaleString()}`
          : baseline
            ? "candidate mode; prior ceiling not enforced"
            : "baseline pending; not enforced";
    console.log(
      `  ✓ ${scenario.padEnd(32)} max ${detail.max
        .toLocaleString()
        .padStart(9)} | avg ${average
        .toLocaleString()
        .padStart(9)} | n=${detail.count.toString().padStart(2)} | guard ${guard}`
    );
  });

  if (
    ALL_COMPUTE_SCENARIOS.every((scenario) =>
      computeScenarioDetails.has(scenario)
    )
  ) {
    console.log("\nFinished-binary baseline candidates (accept only if the full suite passed):");
    ALL_COMPUTE_SCENARIOS.forEach((scenario) => {
      const measuredMaximum = computeScenarioDetails.get(scenario)!.max;
      const ceiling = computeCeiling(measuredMaximum);
      console.log(
        `  ${scenario}: { measuredMaximum: ${measuredMaximum}n, ceiling: ${ceiling}n },`
      );
    });
  }

  if (externalTransferHookCompute) {
    const average =
      externalTransferHookCompute.total / BigInt(externalTransferHookCompute.count);
    console.log(
      `\nExternal Token-2022 transfer-hook transaction: max ${externalTransferHookCompute.max.toLocaleString()} CU | avg ${average.toLocaleString()} CU | n=${externalTransferHookCompute.count}`
    );
  } else {
    console.log("\nExternal Token-2022 transfer-hook transaction: not measured");
  }
}

function printComputeUnitReport() {
  if (measuredTransactionCount === 0) {
    console.log("\nLiteSVM Compute Units: no successful transaction metadata recorded");
    return;
  }

  const average = measuredTransactionTotal / BigInt(measuredTransactionCount);
  console.log("\nLiteSVM Compute-Unit Report");
  console.log(
    `Successful transactions: ${measuredTransactionCount} | average: ${average.toLocaleString()} CU | maximum: ${measuredTransactionMax.toLocaleString()} CU`
  );
  console.log(
    `Top-level Dusk instruction maxima (${LITESVM_COMPUTE_UNIT_LIMIT.toLocaleString()}-CU test limit):`
  );

  Array.from(computeUnitDetails.entries())
    .sort((left, right) =>
      left[1].max === right[1].max
        ? left[0].localeCompare(right[0])
        : left[1].max > right[1].max
          ? -1
          : 1
    )
    .forEach(([instructionName, detail]) => {
      const averageForInstruction = detail.total / BigInt(detail.count);
      const headroomBps =
        10_000n - (detail.max * 10_000n) / LITESVM_COMPUTE_UNIT_LIMIT;
      console.log(
        `  ${instructionLabel(instructionName).padEnd(28)} max ${detail.max
          .toLocaleString()
          .padStart(7)} | avg ${averageForInstruction
          .toLocaleString()
          .padStart(7)} | n=${detail.count
          .toString()
          .padStart(2)} | headroom ${(Number(headroomBps) / 100).toFixed(2)}%`
      );
    });
}

/**
 * Get the coverage report
 */
export function getCoverageReport() {
  const aggregate = coverageDataFor(ALL_INSTRUCTIONS);
  const signature = reportSignature();

  if (signature === lastPrintedReportSignature) {
    return {
      covered: aggregate.covered,
      total: aggregate.total,
      percentage: parseFloat(aggregate.percentage),
      testedInstructions: aggregate.testedInstructions.map(instructionLabel),
      untestedInstructions: aggregate.untestedInstructions.map(instructionLabel),
    };
  }
  lastPrintedReportSignature = signature;

  console.log("\n" + "═".repeat(70));
  console.log("📊 INSTRUCTION SMOKE COVERAGE REPORT");
  console.log("═".repeat(70));
  console.log(
    "This tracks whether each instruction is exercised by at least one LiteSVM test."
  );
  console.log(
    "It is not statement, branch, invariant, or full behavioral coverage."
  );

  printCoverageSection("Dusk Instruction Smoke Coverage", ALL_INSTRUCTIONS);
  printComputeUnitReport();
  printComputeScenarioReport();

  console.log("\n" + "═".repeat(70));
  console.log(
    `Aggregate Smoke Coverage: ${aggregate.percentage}% | Instructions Exercised: ${aggregate.covered}/${aggregate.total}`
  );
  console.log("═".repeat(70) + "\n");

  return {
    covered: aggregate.covered,
    total: aggregate.total,
    percentage: parseFloat(aggregate.percentage),
    testedInstructions: aggregate.testedInstructions.map(instructionLabel),
    untestedInstructions: aggregate.untestedInstructions.map(instructionLabel),
  };
}

/**
 * Reset coverage tracking (for new test suite)
 */
export function resetCoverage() {
  testedInstructions.clear();
  instructionDetails.clear();
  computeUnitDetails.clear();
  computeScenarioDetails.clear();
  externalTransferHookCompute = undefined;
  measuredTransactionCount = 0;
  measuredTransactionTotal = 0n;
  measuredTransactionMax = 0n;
  lastPrintedReportSignature = undefined;
}

/**
 * Get current coverage as object
 */
export function getCoverageData() {
  const data = coverageDataFor(ALL_INSTRUCTIONS);

  return {
    covered: data.covered,
    total: data.total,
    percentage: data.percentage,
    testedInstructions: data.testedInstructions.map(instructionLabel),
    untestedInstructions: data.untestedInstructions.map(instructionLabel),
  };
}
