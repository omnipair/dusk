import { BorshCoder, type Idl, type IdlTypes } from "@coral-xyz/anchor";

import IDL from "./idl_v2.js";
import type { Dusk } from "./types_v2.js";

const coder = new BorshCoder(IDL as unknown as Idl);

type PreviewTypeNamed<N extends Dusk["types"][number]["name"]> = Extract<
  Dusk["types"][number],
  { name: N }
>;
type DuskPreviewIdl = {
  address: Dusk["address"];
  metadata: Dusk["metadata"];
  instructions: [];
  types: [
    PreviewTypeNamed<"liquidationHealth">,
    PreviewTypeNamed<"liquidationRates">,
    PreviewTypeNamed<"addLiquidityPreview">,
    PreviewTypeNamed<"borrowCapacityPreview">,
    PreviewTypeNamed<"borrowPositionCapacityPreview">,
    PreviewTypeNamed<"borrowPositionPreview">,
    PreviewTypeNamed<"hlpDepositCapacityPreview">,
    PreviewTypeNamed<"hlpExitPreview">,
    PreviewTypeNamed<"hlpDepositStatus">,
    PreviewTypeNamed<"hlpOrderTriggerPreview">,
    PreviewTypeNamed<"marketAsset">,
    PreviewTypeNamed<"marketHealth">,
    PreviewTypeNamed<"marketPreview">,
    PreviewTypeNamed<"positionDebtSidePreview">,
    PreviewTypeNamed<"previewAmm">,
    PreviewTypeNamed<"previewLeverage">,
    PreviewTypeNamed<"previewLeverageCollateral">,
    PreviewTypeNamed<"previewOutflow">,
    PreviewTypeNamed<"previewSide">,
    PreviewTypeNamed<"swapPreview">,
  ];
};
type DuskPreviewTypes = IdlTypes<DuskPreviewIdl>;

export type HlpExitPreview = DuskPreviewTypes["hlpExitPreview"];
export type HlpDepositCapacityPreview = DuskPreviewTypes["hlpDepositCapacityPreview"];
export type MarketPreview = DuskPreviewTypes["marketPreview"];
export type AddLiquidityPreview = DuskPreviewTypes["addLiquidityPreview"];
export type SwapPreview = DuskPreviewTypes["swapPreview"];
export type BorrowCapacityPreview = DuskPreviewTypes["borrowCapacityPreview"];
export type BorrowPositionCapacityPreview = DuskPreviewTypes["borrowPositionCapacityPreview"];
export type BorrowPositionPreview = DuskPreviewTypes["borrowPositionPreview"];
export type HlpOrderTriggerPreview = DuskPreviewTypes["hlpOrderTriggerPreview"];
export type OutflowPreview = DuskPreviewTypes["previewOutflow"];

export const PREVIEW_RETURN_TYPES = {
  previewHlpDepositCapacity: "HlpDepositCapacityPreview",
  previewHlpExit: "HlpExitPreview",
  previewMarket: "MarketPreview",
  previewAddLiquidity: "AddLiquidityPreview",
  previewSwap: "SwapPreview",
  previewBorrowCapacity: "BorrowCapacityPreview",
  previewBorrowPosition: "BorrowPositionPreview",
  previewBorrowPositionCapacity: "BorrowPositionCapacityPreview",
  previewHlpOrderTrigger: "HlpOrderTriggerPreview",
  previewOutflow: "PreviewOutflow",
} as const;

export type PreviewInstructionName = keyof typeof PREVIEW_RETURN_TYPES;
export type PreviewReturnTypeName = (typeof PREVIEW_RETURN_TYPES)[PreviewInstructionName];

type PreviewReturnByIdlType = {
  HlpDepositCapacityPreview: HlpDepositCapacityPreview;
  HlpExitPreview: HlpExitPreview;
  MarketPreview: MarketPreview;
  AddLiquidityPreview: AddLiquidityPreview;
  SwapPreview: SwapPreview;
  BorrowCapacityPreview: BorrowCapacityPreview;
  BorrowPositionPreview: BorrowPositionPreview;
  BorrowPositionCapacityPreview: BorrowPositionCapacityPreview;
  HlpOrderTriggerPreview: HlpOrderTriggerPreview;
  PreviewOutflow: OutflowPreview;
};

export type PreviewReturnForType<T extends PreviewReturnTypeName> = PreviewReturnByIdlType[T];
export type PreviewReturnForInstruction<T extends PreviewInstructionName> =
  PreviewReturnByIdlType[(typeof PREVIEW_RETURN_TYPES)[T]];

export type PreviewReturnData =
  | Buffer
  | Uint8Array
  | string
  | readonly [string, BufferEncoding]
  | {
      data:
        | Buffer
        | Uint8Array
        | string
        | readonly [string, BufferEncoding];
    };

export function decodePreviewReturnData<T extends PreviewReturnTypeName>(
  typeName: T,
  returnData: PreviewReturnData
): PreviewReturnForType<T> {
  const decoded = coder.types.decode(typeName, previewReturnDataBytes(returnData));
  return camelizeKeys(decoded) as PreviewReturnForType<T>;
}

export function decodePreviewInstructionReturnData<T extends PreviewInstructionName>(
  instructionName: T,
  returnData: PreviewReturnData
): PreviewReturnForInstruction<T> {
  return decodePreviewReturnData(
    PREVIEW_RETURN_TYPES[instructionName],
    returnData
  ) as PreviewReturnForInstruction<T>;
}

export function decodePreviewMarketReturnData(returnData: PreviewReturnData): MarketPreview {
  return decodePreviewReturnData("MarketPreview", returnData);
}

export function decodePreviewAddLiquidityReturnData(
  returnData: PreviewReturnData
): AddLiquidityPreview {
  return decodePreviewReturnData("AddLiquidityPreview", returnData);
}

export function decodePreviewSwapReturnData(returnData: PreviewReturnData): SwapPreview {
  return decodePreviewReturnData("SwapPreview", returnData);
}

export function decodePreviewHlpOrderTriggerReturnData(
  returnData: PreviewReturnData
): HlpOrderTriggerPreview {
  return decodePreviewReturnData("HlpOrderTriggerPreview", returnData);
}

export function decodePreviewOutflowReturnData(returnData: PreviewReturnData): OutflowPreview {
  return decodePreviewReturnData("PreviewOutflow", returnData);
}

/** Room a payout of `asset` its holder cannot size (a harvest, a referral
 * claim, a repaid leverage withdrawal) has now. Payouts share the borrow
 * lane, 75% of each meter's cap, so this is the side's borrow room: the
 * smaller of its two meters. Such a payout pays at most this and leaves the rest
 * owed; with no room it reverts `OutflowLimitExceeded`. `preview_outflow`
 * applies the futarchy authority's current share, which a market adopts at
 * its next interest accrual. */
export function outflowPayoutRoom(preview: OutflowPreview, asset: "base" | "quote"): bigint {
  return BigInt((asset === "base" ? preview.baseBorrow : preview.quoteBorrow).toString());
}

export function decodePreviewBorrowCapacityReturnData(
  returnData: PreviewReturnData
): BorrowCapacityPreview {
  return decodePreviewReturnData("BorrowCapacityPreview", returnData);
}

export function decodePreviewBorrowPositionReturnData(
  returnData: PreviewReturnData
): BorrowPositionPreview {
  return decodePreviewReturnData("BorrowPositionPreview", returnData);
}

export function previewReturnDataBytes(returnData: PreviewReturnData): Buffer {
  if (returnData instanceof Uint8Array) {
    return Buffer.from(returnData);
  }
  if (typeof returnData === "string") {
    return Buffer.from(returnData, "base64");
  }
  if (isEncodedReturnTuple(returnData)) {
    return Buffer.from(returnData[0], returnData[1]);
  }
  return previewReturnDataBytes(returnData.data);
}

function isEncodedReturnTuple(
  returnData: PreviewReturnData
): returnData is readonly [string, BufferEncoding] {
  return Array.isArray(returnData);
}

function camelizeKeys(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(camelizeKeys);
  }
  if (!isPlainRecord(value)) {
    return value;
  }

  return Object.fromEntries(
    Object.entries(value).map(([key, child]) => [camelizeKey(key), camelizeKeys(child)])
  );
}

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  if (value === null || typeof value !== "object") {
    return false;
  }
  const prototype = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}

function camelizeKey(key: string): string {
  const snakeToCamel = key.replace(/_([a-z0-9])/g, (_, char: string) => char.toUpperCase());
  return snakeToCamel.charAt(0).toLowerCase() + snakeToCamel.slice(1);
}

export function decodePreviewBorrowPositionCapacityReturnData(returnData: PreviewReturnData): BorrowPositionCapacityPreview {
  return decodePreviewReturnData("BorrowPositionCapacityPreview", returnData);
}

export function decodePreviewHlpExitReturnData(returnData: PreviewReturnData): HlpExitPreview {
  return decodePreviewReturnData("HlpExitPreview", returnData);
}

export function decodePreviewHlpDepositCapacityReturnData(
  returnData: PreviewReturnData
): HlpDepositCapacityPreview {
  return decodePreviewReturnData("HlpDepositCapacityPreview", returnData);
}
