import { ComputeBudgetProgram, type TransactionInstruction } from "@solana/web3.js";
import { oracleComputeBudgetInstructions, type OraclePolicyInput } from "./oracle.js";

type Integer = { toString(): string };

/** The market fields a compute limit depends on; every fetched `Market` has them. */
export interface ComputeBudgetMarket {
  oracle?: { policy: Pick<OraclePolicyInput, "lambdaBps"> };
  config: { amm: { peakAmplificationNad: Integer } };
  baseHlpVault: { hlpSupply: Integer; residualExposure: Integer };
  quoteHlpVault: { hlpSupply: Integer; residualExposure: Integer };
}

/** Instructions that can exceed Solana's default 200,000 compute units. */
export type ComputeBudgetAction = "swap" | "liquidity" | "lending" | "leverage";

/**
 * Compute-unit limits on a native-priced market, by the curve and whether an
 * hLP vault is live. Each covers the most a single Dusk instruction cost on
 * the finished binary over random markets and histories, from a small pool to
 * one of a trillion tokens a side, plus at least 10%. Leverage takes the transaction
 * maximum: a trade there re-prices the market and the position, and plans
 * often add orders to it. Accounts a transfer hook adds cost extra.
 */
export const COMPUTE_UNIT_LIMITS: Readonly<Record<ComputeBudgetAction, {
  readonly cpmm: number;
  readonly cpmmHlp: number;
  readonly concentrated: number;
  readonly concentratedHlp: number;
}>> = {
  swap: { cpmm: 250_000, cpmmHlp: 550_000, concentrated: 600_000, concentratedHlp: 1_000_000 },
  liquidity: { cpmm: 300_000, cpmmHlp: 350_000, concentrated: 550_000, concentratedHlp: 700_000 },
  lending: { cpmm: 350_000, cpmmHlp: 350_000, concentrated: 450_000, concentratedHlp: 500_000 },
  leverage: { cpmm: 1_400_000, cpmmHlp: 1_400_000, concentrated: 1_400_000, concentratedHlp: 1_400_000 },
};

/** The compute limit that creates a market with its mints and metadata. */
export const MARKET_CREATION_COMPUTE_UNIT_LIMIT = 800_000;

const ACTION_BY_INSTRUCTION: ReadonlyMap<string, ComputeBudgetAction> = new Map(Object.entries({
  swap: "swap",
  addLiquidity: "liquidity",
  removeLiquidity: "liquidity",
  depositCollateral: "lending",
  withdrawCollateral: "lending",
  withdrawAllCollateral: "lending",
  donateCollateral: "lending",
  borrow: "lending",
  repay: "lending",
  repayLeverage: "lending",
  addLeverageMargin: "lending",
  openLeverage: "leverage",
  increaseLeverage: "leverage",
  decreaseLeverage: "leverage",
  closeLeverage: "leverage",
  delegatedCloseLeverage: "leverage",
}));

/** The compute limit `action` needs on `market` when it is native-priced. */
export function computeUnitLimit(action: ComputeBudgetAction, market: ComputeBudgetMarket): number {
  const nonzero = (value: Integer) => BigInt(value.toString()) !== 0n;
  const hlp = [market.baseHlpVault, market.quoteHlpVault]
    .some(vault => nonzero(vault.hlpSupply) || nonzero(vault.residualExposure));
  // A peak amplification of one (NAD) is the CPMM.
  const concentrated = BigInt(market.config.amm.peakAmplificationNad.toString()) > 1_000_000_000n;
  const limits = COMPUTE_UNIT_LIMITS[action];
  return concentrated
    ? (hlp ? limits.concentratedHlp : limits.concentrated)
    : (hlp ? limits.cpmmHlp : limits.cpmm);
}

/**
 * The budget of `action` at `units` on a native-priced market. A leverage
 * trade also takes a larger heap: an opening across a curve-ramp step comes
 * close to the default 32 KiB.
 */
export function nativeComputeBudget(action: ComputeBudgetAction, units: number): TransactionInstruction[] {
  const limit = ComputeBudgetProgram.setComputeUnitLimit({ units });
  return action === "leverage"
    ? [ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }), limit]
    : [limit];
}

/**
 * The compute-budget instructions to lead a transaction with. Transaction
 * builders add them; a bare instruction cannot carry them, so add them once
 * when composing raw instructions, before binding any instruction index. The
 * runtime rejects a second limit or heap request in one transaction: replace
 * the limit in place to size it from a simulation, and raise it when other
 * instructions share the transaction. An oracle-guided market takes the oracle
 * heap and compute budget for every instruction.
 */
export function computeBudgetInstructions(
  action: ComputeBudgetAction,
  market: ComputeBudgetMarket,
): TransactionInstruction[] {
  const oracle = oracleComputeBudgetInstructions(market.oracle?.policy);
  return oracle.length > 0
    ? oracle
    : nativeComputeBudget(action, computeUnitLimit(action, market));
}

/** What `computeBudgetInstructions` calls the instruction, if it needs a budget. */
export function computeBudgetAction(instruction: string): ComputeBudgetAction | undefined {
  return ACTION_BY_INSTRUCTION.get(instruction);
}
