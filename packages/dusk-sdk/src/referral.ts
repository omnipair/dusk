import {
  createTransferCheckedWithTransferHookInstruction,
  getMint,
  getTransferHook,
  TOKEN_2022_PROGRAM_ID,
  TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
import {
  PublicKey,
  type AccountMeta,
  type Commitment,
  type Connection,
} from "@solana/web3.js";

import { address, type AddressLike } from "./address.js";
import {
  deriveReferralAccrualAddress,
  deriveReferralPartnerAddress,
} from "./constants.js";

export const REFERRAL_BPS_DENOMINATOR = 10_000;
export const MAX_REFERRAL_INTEREST_SHARE_BPS = REFERRAL_BPS_DENOMINATOR;

export type IntegerLike = bigint | number | string | { toString(): string };

export interface ReferralInterestQuote {
  interestPaid: bigint;
  protocolInterestRevenue: bigint;
  interestShareBps: number;
  referralAmount: bigint;
}

export function referralBindingInterestShareBps(params: {
  configuredShareBps: number;
  maxShareBps: number;
  active?: boolean;
}): number {
  assertReferralInterestShareBps(params.configuredShareBps);
  assertReferralInterestShareBps(params.maxShareBps);
  if (params.active === false) throw new Error("Referral partner is inactive");
  return Math.min(params.configuredShareBps, params.maxShareBps);
}

/** Estimates referral commission by applying the partner's share to one payment's protocol revenue.
 * @deprecated Use `quoteReferralInterestShareWithCarry` for the on-chain commission. */
export function quoteReferralInterestShare(params: {
  interestPaid: IntegerLike;
  protocolInterestRevenue: IntegerLike;
  interestShareBps: number;
}): ReferralInterestQuote {
  assertReferralInterestShareBps(params.interestShareBps);
  const interestPaid = BigInt(params.interestPaid.toString());
  if (interestPaid < 0n) throw new Error("interestPaid must be non-negative");
  const protocolInterestRevenue = BigInt(params.protocolInterestRevenue.toString());
  if (protocolInterestRevenue < 0n || protocolInterestRevenue > interestPaid) {
    throw new Error("protocolInterestRevenue must be between 0 and interestPaid");
  }
  const referralAmount =
    (protocolInterestRevenue * BigInt(params.interestShareBps)) /
    BigInt(REFERRAL_BPS_DENOMINATOR);
  return {
    interestPaid,
    protocolInterestRevenue,
    interestShareBps: params.interestShareBps,
    referralAmount,
  };
}

export function assertReferralInterestShareBps(shareBps: number): void {
  assertBps(shareBps, "referral interest share");
}

const U64_MAX = (1n << 64n) - 1n;
const U128_MAX = (1n << 128n) - 1n;
const COMMISSION_SCALE = BigInt(REFERRAL_BPS_DENOMINATOR) << 64n;

function referralInteger(input: IntegerLike, max: bigint, name: string): bigint {
  if (typeof input === "number" && !Number.isSafeInteger(input)) {
    throw new RangeError(`${name} must be a safe integer when supplied as a number`);
  }
  const decimal = input.toString();
  if (!/^\d+$/.test(decimal)) throw new RangeError(`${name} must be an unsigned integer`);
  const value = BigInt(decimal);
  if (value > max) throw new RangeError(`${name} is out of range`);
  return value;
}

/** Commission credited to a bound referral partner for one payment.
 * earnedProtocolQ64 is the historical protocol earnings attributable to the
 * repaid shares, in atoms scaled by 2^64. Read pendingCommission from the
 * partner's accrual account for this market and debt mint. Use the returned
 * nextPendingCommission for a subsequent payment against the same account. */
export function quoteReferralInterestShareWithCarry(params: {
  interestPaid: IntegerLike;
  protocolInterestRevenue: IntegerLike;
  interestShareBps: number;
  earnedProtocolQ64: IntegerLike;
  pendingCommission: { wholeAtoms: IntegerLike; fractionalUnits: IntegerLike };
}) {
  const { interestShareBps, pendingCommission } = params;
  assertReferralInterestShareBps(interestShareBps);
  const interestPaid = referralInteger(params.interestPaid, U64_MAX, "interestPaid");
  const protocolInterestRevenue = referralInteger(params.protocolInterestRevenue, interestPaid, "protocolInterestRevenue");
  const earnedProtocolQ64 = referralInteger(params.earnedProtocolQ64, U128_MAX, "earnedProtocolQ64");
  const wholeAtoms = referralInteger(pendingCommission.wholeAtoms, U128_MAX, "wholeAtoms");
  const fractionalUnits = referralInteger(pendingCommission.fractionalUnits, COMMISSION_SCALE - 1n, "fractionalUnits");

  const commissionUnits = earnedProtocolQ64 * BigInt(interestShareBps) + fractionalUnits;
  const available = wholeAtoms + commissionUnits / COMMISSION_SCALE;
  if (available > U128_MAX) throw new RangeError("Pending referral commission exceeds u128");
  const referralAmount = available < protocolInterestRevenue ? available : protocolInterestRevenue;
  return {
    interestPaid, protocolInterestRevenue, interestShareBps, referralAmount,
    nextPendingCommission: {
      wholeAtoms: available - referralAmount,
      fractionalUnits: commissionUnits % COMMISSION_SCALE,
    },
  };
}

export async function tokenProgramForMint(
  connection: Connection,
  mint: AddressLike,
  commitment?: Commitment
): Promise<PublicKey> {
  const mintKey = address(mint);
  const account = await connection.getAccountInfo(mintKey, commitment);
  if (!account) {
    throw new Error(`Mint account not found: ${mintKey.toBase58()}`);
  }
  if (account.owner.equals(TOKEN_PROGRAM_ID) || account.owner.equals(TOKEN_2022_PROGRAM_ID)) {
    return account.owner;
  }
  throw new Error(`Unsupported mint owner: ${account.owner.toBase58()}`);
}

export interface ReferralAccrualAddresses {
  referralPartner: PublicKey;
  referralAccrual: PublicKey;
}

export function referralAccrualAddresses(params: {
  referrer: AddressLike;
  market: AddressLike;
  assetMint: AddressLike;
  /** The Dusk deployment; defaults to `DUSK_PROGRAM_ID`. */
  programId?: AddressLike;
}): ReferralAccrualAddresses {
  const referrer = address(params.referrer);
  const market = address(params.market);
  const assetMint = address(params.assetMint);
  const programId = params.programId === undefined ? undefined : address(params.programId);
  const [referralPartner] = deriveReferralPartnerAddress(referrer, programId);
  const [referralAccrual] = deriveReferralAccrualAddress(
    referralPartner,
    market,
    assetMint,
    programId
  );
  return { referralPartner, referralAccrual };
}

function assertBps(value: number, label: string): void {
  if (!Number.isInteger(value) || value < 0 || value > REFERRAL_BPS_DENOMINATOR) {
    throw new Error(`${label} must be between 0 and ${REFERRAL_BPS_DENOMINATOR} bps`);
  }
}

export interface TransferHookTransfer {
  source: AddressLike;
  mint: AddressLike;
  destination: AddressLike;
  authority: AddressLike;
  amount: IntegerLike;
  decimals: number;
  tokenProgram?: AddressLike;
}

/**
 * Resolve the union of Token-2022 hook accounts required by one or more CPIs.
 * Dusk resolves the correct subset on-chain for each exact transfer.
 */
export async function resolveTransferHookAccountMetas(
  connection: Connection,
  transfers: readonly TransferHookTransfer[],
  commitment?: Commitment
): Promise<AccountMeta[]> {
  const merged = new Map<string, AccountMeta>();
  for (const transfer of transfers) {
    const mint = address(transfer.mint);
    const tokenProgram = transfer.tokenProgram
      ? address(transfer.tokenProgram)
      : await tokenProgramForMint(connection, mint, commitment);
    if (tokenProgram.equals(TOKEN_PROGRAM_ID)) continue;
    const instruction = await createTransferCheckedWithTransferHookInstruction(
      connection,
      address(transfer.source),
      mint,
      address(transfer.destination),
      address(transfer.authority),
      BigInt(transfer.amount.toString()),
      transfer.decimals,
      [],
      commitment,
      tokenProgram
    );
    const transferHook = getTransferHook(
      await getMint(connection, mint, commitment, tokenProgram)
    );
    for (const meta of instruction.keys.slice(4)) {
      const key = meta.pubkey.toBase58();
      const current = merged.get(key);
      merged.set(key, {
        pubkey: meta.pubkey,
        isSigner: Boolean(current?.isSigner || meta.isSigner),
        isWritable: Boolean(current?.isWritable || meta.isWritable),
      });
    }
    if (transferHook) {
      const key = transferHook.programId.toBase58();
      const current = merged.get(key);
      merged.set(key, {
        pubkey: transferHook.programId,
        isSigner: Boolean(current?.isSigner),
        isWritable: Boolean(current?.isWritable),
      });
    }
  }
  return [...merged.values()];
}
