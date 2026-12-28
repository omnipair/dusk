import type { Program } from "@coral-xyz/anchor";
import {
  createAssociatedTokenAccountIdempotentInstruction,
  getAssociatedTokenAddressSync,
  TOKEN_2022_PROGRAM_ID,
} from "@solana/spl-token";
import {
  AddressLookupTableProgram,
  ComputeBudgetProgram,
  PACKET_DATA_SIZE,
  TransactionMessage,
  VersionedTransaction,
  type AccountMeta,
  type AddressLookupTableAccount,
  type PublicKey,
  type TransactionInstruction,
} from "@solana/web3.js";
import { address, type AddressLike } from "./address.js";
import { MIN_AMOUNT_DECIMALS } from "./constants.js";
import { DuskGet } from "./get.js";
import { assertCurrentMarketLayout } from "./market-layout.js";
import { integerBN } from "./parameters.js";
import type { AddLiquidityPreview } from "./preview.js";
import { tokenProgramForMint } from "./referral.js";
import { DuskTransactionSizeError, serializedTransactionSize } from "./transaction-size.js";
import type { Market } from "./type-aliases.js";
import type { Dusk as DuskIdl } from "./types_v2.js";
import {
  DuskWrite,
  type HlpLiquidityBuild,
  type HlpLiquidityBuildOptions,
  type RawAmount,
  type WithdrawSingleSidedParams,
} from "./write.js";

/** srLP the program locks at a market's first deposit (`MIN_LIQUIDITY`). No
 * one holds it, so it never leaves the pool. */
export const SRLP_LOCKED_MINIMUM = 1_000n;

/** Default `marginBps`: the unblocking srLP deposit carries twice the funding
 * the vaults owe in each asset. About one times is the boundary; the second
 * covers funding that accrues before the transaction lands and a pairing ratio
 * away from the curve reserves. The deposit comes back in the same transaction,
 * so the margin costs no value, only the tokens to hold for it. */
export const HLP_EXIT_UNBLOCK_MARGIN_BPS = 20_000;

/** Default `slippageBps` on the floors of what the srLP withdrawal returns. */
export const HLP_EXIT_UNBLOCK_SLIPPAGE_BPS = 100;

// Funding that may accrue between the read and the landing, on top of the
// funding owed at the read, when the withdrawal floors subtract it: 10%.
const FUNDING_DRIFT_BPS = 1_000n;
// A share burn floors each side's payout, and the deposit's ceiled charge can
// leave the pool one atom ahead: two atoms a side.
const ROUNDING_ATOMS = 2n;
const BPS = 10_000n;
const NAD = 1_000_000_000n;

type Integer = { toString(): string };
const big = (value: Integer) => BigInt(value.toString());
const ceilDiv = (numerator: bigint, denominator: bigint) => (numerator + denominator - 1n) / denominator;
const max = (...values: bigint[]) => values.reduce((a, b) => (a > b ? a : b));

/** The market fields the plan reads; a fetched `Market` has them. */
export interface HlpExitUnblockMarket {
  version: Market["version"];
  reduceOnly: boolean;
  baseSide: { assetDecimals: number; shares: { srlpSupply: Integer; forfeitedSrlpSupply: Integer } };
  quoteSide: { assetDecimals: number };
  baseHlpVault: { debtShares: Integer; debtPrincipal: Integer; srlpShares: Integer };
  quoteHlpVault: { debtShares: Integer; debtPrincipal: Integer; srlpShares: Integer };
  amm: { frozenHlpMask: number };
  tranches: { juniorReserveShares: Integer };
}

/** The `previewMarket` fields the plan reads: borrow indexes accrued to the
 * preview slot, and the ordinary inventory and curve reserves there. */
export interface HlpExitUnblockPreview {
  base: { borrowIndexNad: Integer };
  quote: { borrowIndexNad: Integer };
  amm: {
    ordinaryBaseReserveNad: Integer;
    ordinaryQuoteReserveNad: Integer;
    executableBaseReserve: Integer;
    executableQuoteReserve: Integer;
  };
}

/** Whether an hLP exit needs an srLP deposit beside it, and its size. */
export interface HlpExitUnblockPlan {
  /** The ordinary inventory cannot supply the funding the vaults owe (with the
   * margin), so the exit's funding settlement is refused. */
  required: boolean;
  /** Funding owed at the preview slot, raw atoms: `base` by the quote vault,
   * `quote` by the base vault. A frozen vault's is left out: it settles none. */
  owedFunding: { base: bigint; quote: bigint };
  /** The ordinary curve inventory, raw atoms: the reserves outside the vaults'
   * claims, held by ordinary srLP, the locked minimum and junior. */
  ordinaryInventory: { base: bigint; quote: bigint };
  /** srLP held outside the vaults, the locked minimum, junior and forfeited
   * shares. Zero when only the locked minimum is left beside the vaults. */
  ordinarySrlp: bigint;
  marginBps: number;
  /** srLP deposit caps, raw atoms, paired at the curve reserves' ratio so each
   * side carries `marginBps` of the funding owed in it. Zero when not required. */
  deposit: { base: bigint; quote: bigint };
  /** Why the deposit cannot run although it is required: a reduce-only market
   * or a frozen vault refuses srLP deposits. */
  unavailable?: "reduceOnly" | "frozenVault" | "emptyPool";
}

function assertBps(value: number, label: string, min: number, maxValue: number): bigint {
  if (!Number.isInteger(value) || value < min || value > maxValue) {
    throw new RangeError(`${label} must be an integer from ${min} to ${maxValue}`);
  }
  return BigInt(value);
}

/** Funding a vault owes beyond its principal at `index`, floored at zero. */
function owedFunding(vault: HlpExitUnblockMarket["baseHlpVault"], index: Integer): bigint {
  const debt = big(vault.debtShares) * big(index) / NAD;
  const principal = big(vault.debtPrincipal);
  return debt > principal ? debt - principal : 0n;
}

/**
 * Plans an hLP exit beside a pool whose ordinary srLP is down to the locked
 * minimum. Every exit through the SDK settles the funding both vaults owe
 * first, and the settlement takes the funding each vault owes in its borrowed
 * asset from the ordinary inventory at the mark. When that inventory cannot
 * supply it, the exit fails (`InsufficientLiquidity`; `DenominatorOverflow`
 * without the vaults' srLP accounts). An srLP deposit of about the funding owed
 * in each asset supplies it, and the holder takes the deposit back after the
 * exit, at the mark. `required` is set when either asset's ordinary inventory
 * is below `marginBps` of the funding owed in it.
 *
 * Read `market` and `preview` (`previewMarket`) from the same slot; the
 * preview accrues the borrow indexes the funding is measured at.
 */
export function planHlpExitUnblock(input: {
  market: HlpExitUnblockMarket;
  preview: HlpExitUnblockPreview;
  marginBps?: number;
}): HlpExitUnblockPlan {
  const { market, preview } = input;
  assertCurrentMarketLayout(market);
  const marginBps = input.marginBps ?? HLP_EXIT_UNBLOCK_MARGIN_BPS;
  const margin = assertBps(marginBps, "marginBps", 10_000, 1_000_000);
  const frozen = market.amm.frozenHlpMask;
  // The base vault borrows quote and the quote vault borrows base.
  const owed = {
    base: (frozen & 2) !== 0 ? 0n : owedFunding(market.quoteHlpVault, preview.base.borrowIndexNad),
    quote: (frozen & 1) !== 0 ? 0n : owedFunding(market.baseHlpVault, preview.quote.borrowIndexNad),
  };
  const scale = Math.max(MIN_AMOUNT_DECIMALS, market.baseSide.assetDecimals, market.quoteSide.assetDecimals);
  const atoms = (nad: Integer, decimals: number) => big(nad) / 10n ** BigInt(scale - decimals);
  const ordinary = {
    base: atoms(preview.amm.ordinaryBaseReserveNad, market.baseSide.assetDecimals),
    quote: atoms(preview.amm.ordinaryQuoteReserveNad, market.quoteSide.assetDecimals),
  };
  const held = big(market.baseHlpVault.srlpShares) + big(market.quoteHlpVault.srlpShares) + SRLP_LOCKED_MINIMUM
    + big(market.tranches.juniorReserveShares) + big(market.baseSide.shares.forfeitedSrlpSupply);
  const supply = big(market.baseSide.shares.srlpSupply);
  const need = { base: ceilDiv(owed.base * margin, BPS), quote: ceilDiv(owed.quote * margin, BPS) };
  const required = (owed.base > 0n && ordinary.base < need.base) || (owed.quote > 0n && ordinary.quote < need.quote);
  const plan: HlpExitUnblockPlan = {
    required,
    owedFunding: owed,
    ordinaryInventory: ordinary,
    ordinarySrlp: supply > held ? supply - held : 0n,
    marginBps,
    deposit: { base: 0n, quote: 0n },
  };
  if (!required) return plan;
  if (market.reduceOnly) plan.unavailable = "reduceOnly";
  else if (frozen !== 0) plan.unavailable = "frozenVault";
  const reserves = { base: big(preview.amm.executableBaseReserve), quote: big(preview.amm.executableQuoteReserve) };
  if (reserves.base === 0n || reserves.quote === 0n) {
    plan.unavailable ??= "emptyPool";
    return plan;
  }
  // A deposit mints srLP pro rata to the curve reserves, so the caps pair at
  // their ratio; the side that needs more sets both.
  const base = max(need.base, ceilDiv(need.quote * reserves.base, reserves.quote), 1n);
  plan.deposit = { base, quote: max(need.quote, ceilDiv(base * reserves.quote, reserves.base), 1n) };
  return plan;
}

/** Floors on what the srLP withdrawal returns. Each side gives up at most the
 * funding owed in it (settled at the mark for the other side's), so the floor
 * is the side's credit less that funding with accrual headroom and rounding,
 * scaled to the srLP burned and less `slippageBps`. */
export function hlpExitUnblockMinOut(input: {
  plan: Pick<HlpExitUnblockPlan, "owedFunding">;
  deposit: Pick<AddLiquidityPreview, "baseReserveCredit" | "quoteReserveCredit" | "srlpAmount">;
  srlpAmount: bigint;
  slippageBps?: number;
}): { base: bigint; quote: bigint } {
  const slippage = assertBps(input.slippageBps ?? HLP_EXIT_UNBLOCK_SLIPPAGE_BPS, "slippageBps", 0, 10_000);
  const minted = big(input.deposit.srlpAmount);
  if (input.srlpAmount <= 0n || input.srlpAmount > minted) throw new RangeError("srlpAmount must be from 1 to the srLP minted");
  const floor = (credit: Integer, owed: bigint) => {
    const kept = big(credit) - ceilDiv(owed * (BPS + FUNDING_DRIFT_BPS), BPS) - ROUNDING_ATOMS;
    return kept > 0n ? kept * input.srlpAmount / minted * (BPS - slippage) / BPS : 0n;
  };
  return {
    base: floor(input.deposit.baseReserveCredit, input.plan.owedFunding.base),
    quote: floor(input.deposit.quoteReserveCredit, input.plan.owedFunding.quote),
  };
}

/** The market fields `hlpExitResidualAllowance` reads; a fetched `Market` has them. */
export interface HlpExitResidualMarket {
  baseSide: { assetDecimals: number; shares: { srlpSupply: Integer } };
  quoteSide: { assetDecimals: number };
  baseHlpVault: { srlpShares: Integer; quoteHlpLiveReserve: Integer };
  quoteHlpVault: { srlpShares: Integer; baseHlpLiveReserve: Integer };
  amm: { frozenHlpMask: number };
}

/** The `previewMarket` fields it reads: the curve reserves and the base spot. */
export interface HlpExitResidualPreview {
  base: { spotPriceE18: Integer };
  amm: { executableBaseReserve: Integer; executableQuoteReserve: Integer };
}

/**
 * What a vault residual can take from each side of the withdrawal, raw atoms.
 * Between rebuilds a vault's srLP claim on its borrowed asset can differ from
 * its recorded leg (after a write-off, a close, a bucket entry or a release).
 * Where the pool cannot pay the vaults' funding, the deposit cannot settle that
 * residual first (no ordinary book prices it), so the exit's own rebuild
 * settles it at the mark, with the deposit as one of the ordinary owners: the
 * withdrawal then gets its share of the vault's borrowed asset in place of the
 * vault's target asset, or the reverse. Valued at the spot, with the
 * funding's accrual headroom and two atoms of rounding a side.
 */
export function hlpExitResidualAllowance(input: {
  market: HlpExitResidualMarket;
  preview: HlpExitResidualPreview;
  srlpAmount: bigint;
}): { base: bigint; quote: bigint } {
  const { market, preview, srlpAmount } = input;
  const supply = big(market.baseSide.shares.srlpSupply);
  const allowance = { base: 0n, quote: 0n };
  if (supply === 0n || srlpAmount <= 0n) return allowance;
  const frozen = market.amm.frozenHlpMask;
  const baseShares = (frozen & 1) !== 0 ? 0n : big(market.baseHlpVault.srlpShares);
  const quoteShares = (frozen & 2) !== 0 ? 0n : big(market.quoteHlpVault.srlpShares);
  const owners = supply - big(market.baseHlpVault.srlpShares) - big(market.quoteHlpVault.srlpShares) + srlpAmount;
  if (owners <= 0n) return allowance;
  const reserves = { base: big(preview.amm.executableBaseReserve), quote: big(preview.amm.executableQuoteReserve) };
  // Base atoms to quote atoms at the spot (quote per base at 1e18, in amounts
  // scaled to the market's amount decimals), and back.
  const scale = BigInt(Math.max(MIN_AMOUNT_DECIMALS, market.baseSide.assetDecimals, market.quoteSide.assetDecimals));
  const baseScale = 10n ** (scale - BigInt(market.baseSide.assetDecimals));
  const quoteScale = 10n ** (scale - BigInt(market.quoteSide.assetDecimals));
  const price = big(preview.base.spotPriceE18);
  const E18 = 10n ** 18n;
  const toQuote = (base: bigint) => ceilDiv(base * baseScale * price, E18 * quoteScale);
  const toBase = (quote: bigint) => (price === 0n ? 0n : ceilDiv(quote * quoteScale * E18, price * baseScale));
  const share = (amount: bigint) => ceilDiv(amount * srlpAmount * (BPS + FUNDING_DRIFT_BPS), owners * BPS) + ROUNDING_ATOMS;
  // The base vault's quote claim beyond its leg: the rebuild hands the owners
  // that quote and takes its value in base; a shortfall the reverse.
  const baseVault = reserves.quote * baseShares / supply - big(market.baseHlpVault.quoteHlpLiveReserve);
  if (baseShares > 0n && baseVault > 0n) allowance.base += share(toBase(baseVault));
  if (baseShares > 0n && baseVault < 0n) allowance.quote += share(-baseVault);
  const quoteVault = reserves.base * quoteShares / supply - big(market.quoteHlpVault.baseHlpLiveReserve);
  if (quoteShares > 0n && quoteVault > 0n) allowance.quote += share(toQuote(quoteVault));
  if (quoteShares > 0n && quoteVault < 0n) allowance.base += share(-quoteVault);
  return allowance;
}

/** A lookup table holding the accounts of `instructions` but their signers,
 * for a bundled exit too large for a legacy transaction. Submit the create and
 * extend instructions, pay the table's rent, and wait one slot before use. */
export function hlpExitLookupTablePlan(params: {
  payer: PublicKey;
  recentSlot: number;
  instructions: readonly TransactionInstruction[];
}) {
  const [createInstruction, tableAddress] = AddressLookupTableProgram.createLookupTable({
    authority: params.payer,
    payer: params.payer,
    recentSlot: params.recentSlot,
  });
  // A signer of any instruction stays a static key; the payer creates the
  // srLP account for the owner, who signs the rest.
  const seen = new Set<string>(params.instructions.flatMap((instruction) =>
    instruction.keys.filter((key) => key.isSigner).map((key) => key.pubkey.toBase58())));
  const addresses = params.instructions
    .flatMap((instruction) => [...instruction.keys.map((key) => key.pubkey), instruction.programId])
    .filter((key) => {
      const encoded = key.toBase58();
      if (seen.has(encoded)) return false;
      seen.add(encoded);
      return true;
    });
  const extendInstructions = [];
  for (let offset = 0; offset < addresses.length; offset += 20) {
    extendInstructions.push(AddressLookupTableProgram.extendLookupTable({
      lookupTable: tableAddress,
      authority: params.payer,
      payer: params.payer,
      addresses: addresses.slice(offset, offset + 20),
    }));
  }
  return { address: tableAddress, createInstruction, extendInstructions, addresses };
}

/** `withdrawSingleSided` options plus what the unblocking deposit needs. */
export interface HlpExitInstructionOptions extends HlpLiquidityBuildOptions<"withdrawSingleSided"> {
  computeUnitPrice?: number | bigint;
  /** The owner's token accounts the deposit is paid from and returned to;
   * the canonical associated token accounts by default. A missing canonical
   * srLP account is created in the transaction. */
  ownerBaseAccount?: AddressLike;
  ownerQuoteAccount?: AddressLike;
  ownerSrlpAccount?: AddressLike;
  /** Transfer-hook accounts the asset mints need on the deposit and withdrawal. */
  srlpRemainingAccounts?: AccountMeta[];
  /** Deposit size as a multiple of the funding owed, in bps (default `HLP_EXIT_UNBLOCK_MARGIN_BPS`). */
  marginBps?: number;
  /** Below the expected return of each side (default `HLP_EXIT_UNBLOCK_SLIPPAGE_BPS`). */
  slippageBps?: number;
  /** Below the srLP the deposit is quoted to mint (default 0). The withdrawal
   * burns exactly the floor, so with a nonzero value up to that many of the
   * deposit's own srLP can stay with the owner, to withdraw later. */
  srlpSlippageBps?: number;
  /** Explicit floors on the withdrawal; they replace the computed ones. */
  minBaseOut?: RawAmount;
  minQuoteOut?: RawAmount;
}

export interface HlpExitBuildOptions extends HlpExitInstructionOptions {
  recentBlockhash: string;
  /** Active tables for a transaction over the legacy size (`hlpExitLookupTablePlan`). */
  lookupTables?: readonly AddressLookupTableAccount[];
}

/** The deposit and withdrawal around an unblocked exit. */
export interface HlpExitUnblock {
  /** The program's quote of the deposit at the caps: credits, transfers and srLP minted. */
  deposit: AddLiquidityPreview;
  /** srLP the deposit must mint at least and the withdrawal burns. */
  srlpAmount: bigint;
  /** Floors on the withdrawal. */
  minOut: { base: bigint; quote: bigint };
  addInstruction: TransactionInstruction;
  removeInstruction: TransactionInstruction;
}

export interface HlpExitInstructions {
  plan: HlpExitUnblockPlan;
  /** The plain exit as `withdrawSingleSided` builds it. Without `unblock`, the
   * instructions are exactly its transaction's. */
  exit: HlpLiquidityBuild;
  unblock?: HlpExitUnblock;
  /** The transaction's instructions, budgets first. */
  instructions: TransactionInstruction[];
}

export interface HlpExitBuild extends HlpExitInstructions {
  transaction: VersionedTransaction;
}

/** hLP exits that also work beside a pool emptied to the locked minimum. */
export class DuskHlpExits {
  readonly write: DuskWrite;
  readonly get: DuskGet;
  constructor(readonly program: Program<DuskIdl>, feePayer?: AddressLike) {
    this.write = new DuskWrite(program);
    this.get = new DuskGet(program, feePayer);
  }

  /** Reads the market and the program's market preview, and plans. */
  async plan(market: AddressLike, options: { marginBps?: number; marketSnapshot?: Market } = {}) {
    const [state, preview] = await Promise.all([
      options.marketSnapshot ?? this.get.market(market),
      this.get.previewMarket(market),
    ]);
    return { market: state, preview, plan: planHlpExitUnblock({ market: state, preview, marginBps: options.marginBps }) };
  }

  /**
   * An hLP exit as one signed transaction (`buildExitInstructions`). A legacy
   * message is used when it fits, else a v0 message over `lookupTables`
   * (`hlpExitLookupTablePlan` prepares one from the instructions); throws
   * `DuskTransactionSizeError` when neither fits. Never signs or submits.
   */
  async buildExit(params: WithdrawSingleSidedParams, options: HlpExitBuildOptions): Promise<HlpExitBuild> {
    const built = await this.buildExitInstructions(params, options);
    return { ...built, transaction: compile(address(options.payer), options, built.instructions) };
  }

  /**
   * The instructions of an hLP exit. Where `planHlpExitUnblock` finds the pool
   * cannot pay the vaults' funding, they run `addLiquidity` of the planned
   * deposit, the exit, then `removeLiquidity` of the srLP the deposit was
   * quoted to mint, under a 1.4M compute-unit limit and a 256 KiB heap. The
   * owner signs and must hold the deposit (`unblock.deposit` transfer
   * amounts); it comes back at the mark, in a mix tilted by the funding the
   * exit paid. Otherwise they are the plain `withdrawSingleSided` exit's.
   */
  async buildExitInstructions(params: WithdrawSingleSidedParams, options: HlpExitInstructionOptions): Promise<HlpExitInstructions> {
    const marketAddress = address(options.market);
    const { market, preview, plan } = await this.plan(marketAddress, {
      marginBps: options.marginBps,
      marketSnapshot: options.marketSnapshot,
    });
    const exit = await this.write.withdrawSingleSided(params, { ...options, marketSnapshot: market });
    const payer = address(options.payer);
    const price = options.computeUnitPrice === undefined
      ? []
      : [ComputeBudgetProgram.setComputeUnitPrice({ microLamports: options.computeUnitPrice })];
    if (!plan.required) {
      return { plan, exit, instructions: [...price, ...exit.transaction.instructions] };
    }
    if (plan.unavailable) throw new Error(`This exit needs an srLP deposit beside it, which the market refuses (${plan.unavailable})`);

    const owner = address(options.owner);
    const baseMint = address(options.baseMint);
    const quoteMint = address(options.quoteMint);
    const srlpMint = market.srlpMint;
    const connection = this.program.provider.connection;
    const [baseProgram, quoteProgram] = await Promise.all([
      tokenProgramForMint(connection, baseMint),
      tokenProgramForMint(connection, quoteMint),
    ]);
    const canonicalSrlp = getAssociatedTokenAddressSync(srlpMint, owner, true, TOKEN_2022_PROGRAM_ID);
    const accounts = {
      market: marketAddress, owner, baseMint, quoteMint, srlpMint,
      ownerBaseAccount: options.ownerBaseAccount ? address(options.ownerBaseAccount) : getAssociatedTokenAddressSync(baseMint, owner, true, baseProgram),
      ownerQuoteAccount: options.ownerQuoteAccount ? address(options.ownerQuoteAccount) : getAssociatedTokenAddressSync(quoteMint, owner, true, quoteProgram),
      ownerSrlpAccount: options.ownerSrlpAccount ? address(options.ownerSrlpAccount) : canonicalSrlp,
      remainingAccounts: options.srlpRemainingAccounts,
    };

    const deposit = await this.quoteDeposit(marketAddress, baseMint, quoteMint, plan, payer);
    const minted = BigInt(deposit.srlpAmount.toString());
    const srlpSlippage = assertBps(options.srlpSlippageBps ?? 0, "srlpSlippageBps", 0, 10_000);
    const srlpAmount = minted * (BPS - srlpSlippage) / BPS;
    if (srlpAmount === 0n) throw new Error("The unblocking deposit mints no srLP; raise marginBps");
    const floors = hlpExitUnblockMinOut({ plan, deposit, srlpAmount, slippageBps: options.slippageBps });
    const residual = hlpExitResidualAllowance({ market, preview, srlpAmount });
    const computed = {
      base: floors.base > residual.base ? floors.base - residual.base : 0n,
      quote: floors.quote > residual.quote ? floors.quote - residual.quote : 0n,
    };
    const minOut = {
      base: options.minBaseOut === undefined ? computed.base : BigInt(integerBN(options.minBaseOut, "minBaseOut").toString()),
      quote: options.minQuoteOut === undefined ? computed.quote : BigInt(integerBN(options.minQuoteOut, "minQuoteOut").toString()),
    };
    const addInstruction = await this.write.addLiquidityInstruction({
      ...accounts,
      baseDepositAmount: deposit.requestedBaseAmount.toString(),
      quoteDepositAmount: deposit.requestedQuoteAmount.toString(),
      minSrlpAmount: srlpAmount,
    });
    const removeInstruction = await this.write.removeLiquidityInstruction({
      ...accounts,
      srlpAmount,
      minBaseAmountOut: minOut.base,
      minQuoteAmountOut: minOut.quote,
    });
    const instructions = [
      ...price,
      ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }),
      ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }),
      ...exit.setupInstructions,
      ...(accounts.ownerSrlpAccount.equals(canonicalSrlp)
        ? [createAssociatedTokenAccountIdempotentInstruction(payer, canonicalSrlp, owner, srlpMint, TOKEN_2022_PROGRAM_ID)]
        : []),
      addInstruction,
      exit.actionInstruction,
      removeInstruction,
    ];
    return {
      plan,
      exit,
      unblock: { deposit, srlpAmount, minOut, addInstruction, removeInstruction },
      instructions,
    };
  }

  /** The program's quote of the planned deposit. A pairing the program makes
   * away from the curve reserves can leave a side short of its need; the caps
   * then grow by the shortfall once. */
  private async quoteDeposit(
    market: PublicKey,
    baseMint: PublicKey,
    quoteMint: PublicKey,
    plan: HlpExitUnblockPlan,
    feePayer: PublicKey,
  ): Promise<AddLiquidityPreview> {
    const margin = BigInt(plan.marginBps);
    const need = {
      base: ceilDiv(plan.owedFunding.base * margin, BPS),
      quote: ceilDiv(plan.owedFunding.quote * margin, BPS),
    };
    let caps = plan.deposit;
    for (let attempt = 0; ; attempt++) {
      const quoted = await this.get.previewAddLiquidity({
        market, baseMint, quoteMint, feePayer,
        baseDepositAmount: integerBN(caps.base, "baseDepositAmount"),
        quoteDepositAmount: integerBN(caps.quote, "quoteDepositAmount"),
      });
      const credit = { base: big(quoted.baseReserveCredit), quote: big(quoted.quoteReserveCredit) };
      // Shortfall as a ratio in bps, rounded up.
      const short = (side: "base" | "quote") =>
        credit[side] >= need[side] ? BPS : ceilDiv(need[side] * BPS, credit[side] === 0n ? 1n : credit[side]);
      const grow = max(short("base"), short("quote"));
      if (grow === BPS) return quoted;
      if (attempt > 0) throw new Error("The srLP deposit the program quotes cannot carry the funding owed; raise marginBps");
      caps = { base: ceilDiv(caps.base * grow, BPS), quote: ceilDiv(caps.quote * grow, BPS) };
    }
  }
}

function compile(
  payer: PublicKey,
  options: Pick<HlpExitBuildOptions, "recentBlockhash" | "lookupTables">,
  instructions: TransactionInstruction[],
): VersionedTransaction {
  const message = new TransactionMessage({ payerKey: payer, recentBlockhash: options.recentBlockhash, instructions });
  const legacy = message.compileToLegacyMessage();
  if (serializedTransactionSize(legacy) <= PACKET_DATA_SIZE) return new VersionedTransaction(legacy);
  const v0 = message.compileToV0Message([...(options.lookupTables ?? [])]);
  const size = serializedTransactionSize(v0);
  if (size > PACKET_DATA_SIZE) throw new DuskTransactionSizeError(size);
  return new VersionedTransaction(v0);
}
