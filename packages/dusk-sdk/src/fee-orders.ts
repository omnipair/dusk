import type { IdlTypes } from "@coral-xyz/anchor";
import {
  ComputeBudgetProgram,
  PACKET_DATA_SIZE,
  PublicKey,
  SYSVAR_INSTRUCTIONS_PUBKEY,
  SystemProgram,
  TransactionMessage,
  VersionedTransaction,
  type AccountMeta,
  type AddressLookupTableAccount,
  type TransactionInstruction,
} from "@solana/web3.js";
import {
  TOKEN_PROGRAM_ID,
  TOKEN_2022_PROGRAM_ID,
  createAssociatedTokenAccountIdempotentInstruction,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import type { LeverageDelegate } from "./types_delegate.js";
import { type LeverageDelegateProgram, LEVERAGE_DELEGATE_PROGRAM_ID } from "./delegate.js";
import {
  DUSK_PROGRAM_ID,
  buildLpTransferHookAccountMetas,
  deriveEventAuthorityAddress,
  deriveFutarchyAuthorityAddress,
  deriveYieldAccountAddress,
  yieldTokenKindArg,
} from "./constants.js";
import { normalizeInstructionArgs } from "./instruction-args.js";
import { DuskWrite } from "./write.js";
import { createDuskProgram } from "./program.js";
import { assertCurrentMarketLayout } from "./market-layout.js";
import { oracleReadAccounts } from "./oracle.js";
import { marketCreationLookupTablePlan } from "./market-launch.js";
import { DuskTransactionSizeError, serializedTransactionSize } from "./transaction-size.js";

/** What a fee order does with the owner's claimed srLP fees and interest. */
export const FEE_ORDER_ACTION = { reinvest: 1, convertToBase: 2, convertToQuote: 3 } as const;

export function deriveFeeOrderAddress(market: PublicKey, owner: PublicKey,
  programId = LEVERAGE_DELEGATE_PROGRAM_ID): [PublicKey, number] {
  return PublicKey.findProgramAddressSync([Buffer.from("fee_order"), market.toBuffer(), owner.toBuffer()], programId);
}

type Rule = IdlTypes<LeverageDelegate>["feeOrderRule"];

/** The owner's rule. Prices are base prices in quote, scaled by 1e18, compared
 * with the market's risk EMA; 0 leaves a price limit off. Amounts are raw
 * units; `minClaimQuote` is the claim's value in quote at the EMA. */
export type FeeOrderRule = {
  action: (typeof FEE_ORDER_ACTION)[keyof typeof FEE_ORDER_ACTION];
  minClaimQuote: bigint | number | string;
  minIntervalSlots: bigint | number | string;
  minPriceE18?: bigint | number | string;
  maxPriceE18?: bigint | number | string;
  maxSpotEmaGapBps: number;
  slippageBps: number;
  keeperFeeBps: number;
  /** Unix seconds; 0 never expires. */
  expiresAt?: bigint | number | string;
};

type MarketTokens = {
  baseMint: PublicKey; quoteMint: PublicKey; srlpMint: PublicKey;
  baseReserveVault: PublicKey; quoteReserveVault: PublicKey;
  baseTokenProgram: PublicKey; quoteTokenProgram: PublicKey;
  /** The oracle accounts an oracle-guided market's swaps and deposits read; empty on native markets. */
  oracleAccounts: AccountMeta[];
};

/** Keeper orders that put an LP's srLP fees to work. The owner points both
 * srLP yield accounts' recipient at the order; a keeper then claims them, pays
 * its fee and the protocol's, and either reinvests the rest as srLP or converts
 * it to one token, all sent to the owner's canonical accounts. The owner's srLP
 * stays in their wallet. Pointing the recipient back at themselves in Dusk
 * stops the order; cancelling also closes it and returns its rent. Fee orders
 * hold only fee-free mints. */
export class DuskFeeOrders {
  /** `duskProgramId` is the Dusk deployment whose markets the orders use. */
  constructor(readonly program: LeverageDelegateProgram, readonly duskProgramId: PublicKey = DUSK_PROGRAM_ID) {}

  private dusk() {
    return createDuskProgram({ connection: this.program.provider.connection, programId: this.duskProgramId });
  }

  private rule(rule: FeeOrderRule): Rule {
    return normalizeInstructionArgs(this.program.idl, "createFeeOrder", {
      minPriceE18: 0, maxPriceE18: 0, expiresAt: 0, ...rule,
    })[0] as Rule;
  }

  async marketTokens(market: PublicKey): Promise<MarketTokens> {
    const state = assertCurrentMarketLayout(await this.dusk().account.market.fetch(market)) as any;
    const connection = this.program.provider.connection;
    const owner = async (mint: PublicKey) => (await connection.getAccountInfo(mint))!.owner;
    return {
      baseMint: state.baseSide.assetMint, quoteMint: state.quoteSide.assetMint, srlpMint: state.srlpMint,
      baseReserveVault: state.baseSide.reserveVault, quoteReserveVault: state.quoteSide.reserveVault,
      baseTokenProgram: await owner(state.baseSide.assetMint), quoteTokenProgram: await owner(state.quoteSide.assetMint),
      oracleAccounts: oracleReadAccounts(state.oracle.policy),
    };
  }

  /** The order's accounts and the owner's, all derived. */
  accounts(market: PublicKey, owner: PublicKey, tokens: MarketTokens) {
    const order = deriveFeeOrderAddress(market, owner, this.program.programId)[0];
    const yieldAccount = (holder: PublicKey, mint: PublicKey) =>
      deriveYieldAccountAddress(market, holder, tokens.srlpMint, mint, "srlp", this.duskProgramId)[0];
    const ata = (mint: PublicKey, holder: PublicKey, program: PublicKey) =>
      getAssociatedTokenAddressSync(mint, holder, true, program);
    return {
      order,
      agentBaseAccount: ata(tokens.baseMint, order, tokens.baseTokenProgram),
      agentQuoteAccount: ata(tokens.quoteMint, order, tokens.quoteTokenProgram),
      agentSrlpAccount: ata(tokens.srlpMint, order, TOKEN_2022_PROGRAM_ID),
      agentBaseYieldAccount: yieldAccount(order, tokens.baseMint),
      agentQuoteYieldAccount: yieldAccount(order, tokens.quoteMint),
      ownerBaseAccount: ata(tokens.baseMint, owner, tokens.baseTokenProgram),
      ownerQuoteAccount: ata(tokens.quoteMint, owner, tokens.quoteTokenProgram),
      ownerSrlpAccount: ata(tokens.srlpMint, owner, TOKEN_2022_PROGRAM_ID),
      ownerBaseYieldAccount: yieldAccount(owner, tokens.baseMint),
      ownerQuoteYieldAccount: yieldAccount(owner, tokens.quoteMint),
    };
  }

  private recipientInstructions(market: PublicKey, owner: PublicKey, tokens: MarketTokens, recipient: PublicKey) {
    const write = new DuskWrite(this.dusk());
    const accounts = this.accounts(market, owner, tokens);
    return Promise.all([[tokens.baseMint, accounts.ownerBaseYieldAccount], [tokens.quoteMint, accounts.ownerQuoteYieldAccount]]
      .map(([assetMint, yieldAccount]) => write.instruction("setYieldRecipient",
        { tokenKind: yieldTokenKindArg("srlp"), recipient }, {
          accounts: { market, owner, assetMint, lpMint: tokens.srlpMint, yieldAccount },
        })));
  }

  /** Every instruction that opens an order, in order: the order's token and
   * yield accounts, the owner's recipients pointed at it, then the order. The
   * owner signs and pays; the list may need two transactions. */
  async createInstructions(market: PublicKey, owner: PublicKey, rule: FeeOrderRule): Promise<TransactionInstruction[]> {
    const tokens = await this.marketTokens(market);
    const accounts = this.accounts(market, owner, tokens);
    const write = new DuskWrite(this.dusk());
    const ata = (account: PublicKey, mint: PublicKey, program: PublicKey) =>
      createAssociatedTokenAccountIdempotentInstruction(owner, account, accounts.order, mint, program);
    return [
      ata(accounts.agentBaseAccount, tokens.baseMint, tokens.baseTokenProgram),
      ata(accounts.agentQuoteAccount, tokens.quoteMint, tokens.quoteTokenProgram),
      ata(accounts.agentSrlpAccount, tokens.srlpMint, TOKEN_2022_PROGRAM_ID),
      await write.initializeYieldAccountsInstruction({ payer: owner, owner: accounts.order, market,
        lpMint: tokens.srlpMint, baseMint: tokens.baseMint, quoteMint: tokens.quoteMint, tokenKind: "srlp" }),
      ...await this.recipientInstructions(market, owner, tokens, accounts.order),
      await this.program.methods.createFeeOrder(this.rule(rule)).accountsStrict({
        owner, market, baseMint: tokens.baseMint, quoteMint: tokens.quoteMint, srlpMint: tokens.srlpMint,
        order: accounts.order, agentBaseAccount: accounts.agentBaseAccount, agentQuoteAccount: accounts.agentQuoteAccount,
        agentSrlpAccount: accounts.agentSrlpAccount, ownerBaseYieldAccount: accounts.ownerBaseYieldAccount,
        ownerQuoteYieldAccount: accounts.ownerQuoteYieldAccount, agentBaseYieldAccount: accounts.agentBaseYieldAccount,
        agentQuoteYieldAccount: accounts.agentQuoteYieldAccount, systemProgram: SystemProgram.programId,
      }).instruction(),
    ];
  }

  /** Replace the order's rule. The owner signs. */
  async updateInstruction(market: PublicKey, owner: PublicKey, rule: FeeOrderRule) {
    return this.program.methods.updateFeeOrder(this.rule(rule)).accountsStrict({
      owner, order: deriveFeeOrderAddress(market, owner, this.program.programId)[0],
    }).instruction();
  }

  /** Close the order: the recipients return to the owner, any balance the order
   * holds goes to the owner's canonical accounts, and the rent comes back. The
   * owner signs; their three token accounts must exist. */
  async cancelInstruction(market: PublicKey, owner: PublicKey) {
    const tokens = await this.marketTokens(market);
    const a = this.accounts(market, owner, tokens);
    return this.program.methods.cancelFeeOrder().accountsStrict({
      owner, order: a.order, market, baseMint: tokens.baseMint, quoteMint: tokens.quoteMint, srlpMint: tokens.srlpMint,
      agentBaseAccount: a.agentBaseAccount, agentQuoteAccount: a.agentQuoteAccount, agentSrlpAccount: a.agentSrlpAccount,
      ownerBaseAccount: a.ownerBaseAccount, ownerQuoteAccount: a.ownerQuoteAccount, ownerSrlpAccount: a.ownerSrlpAccount,
      ownerBaseYieldAccount: a.ownerBaseYieldAccount, ownerQuoteYieldAccount: a.ownerQuoteYieldAccount,
      duskEventAuthority: deriveEventAuthorityAddress(this.duskProgramId)[0], duskProgram: this.duskProgramId,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
    }).remainingAccounts(this.hookAccounts(market, a.order, owner, tokens)).instruction();
  }

  private hookAccounts(market: PublicKey, from: PublicKey, to: PublicKey, tokens: MarketTokens): AccountMeta[] {
    return buildLpTransferHookAccountMetas({ lpMint: tokens.srlpMint, market, sourceOwner: from, destinationOwner: to,
      baseMint: tokens.baseMint, quoteMint: tokens.quoteMint, tokenKind: "srlp", programId: this.duskProgramId });
  }

  /** Execute an order as `executor`, whose token accounts for both mints receive
   * the keeper fee (canonical ones by default). The treasury's canonical
   * accounts must exist. Swaps on a market with hLP capital carry its accounts. */
  async executeInstruction(order: PublicKey, executor: PublicKey,
    executorAccounts?: { base: PublicKey; quote: PublicKey }) {
    const state = await this.program.account.feeOrder.fetch(order);
    const market = state.market as PublicKey;
    const owner = state.owner as PublicKey;
    const tokens = await this.marketTokens(market);
    const a = this.accounts(market, owner, tokens);
    const futarchyAuthority = deriveFutarchyAuthorityAddress(this.duskProgramId)[0];
    const authority = await (this.dusk().account as any).futarchyAuthority.fetch(futarchyAuthority);
    const treasury = authority.recipients.futarchyTreasury as PublicKey;
    const swapAccounts = await new DuskWrite(this.dusk()).hlpRemainingAccounts(market);
    return this.program.methods.executeFeeOrder({
      swapAccountCount: swapAccounts.length, oracleAccountCount: tokens.oracleAccounts.length,
    }).accountsStrict({
      order, market, futarchyAuthority, baseMint: tokens.baseMint, quoteMint: tokens.quoteMint, srlpMint: tokens.srlpMint,
      baseReserveVault: tokens.baseReserveVault, quoteReserveVault: tokens.quoteReserveVault, owner,
      ownerBaseAccount: a.ownerBaseAccount, ownerQuoteAccount: a.ownerQuoteAccount, ownerSrlpAccount: a.ownerSrlpAccount,
      ownerBaseYieldAccount: a.ownerBaseYieldAccount, ownerQuoteYieldAccount: a.ownerQuoteYieldAccount,
      agentBaseAccount: a.agentBaseAccount, agentQuoteAccount: a.agentQuoteAccount, agentSrlpAccount: a.agentSrlpAccount,
      agentBaseYieldAccount: a.agentBaseYieldAccount, agentQuoteYieldAccount: a.agentQuoteYieldAccount, executor,
      executorBaseAccount: executorAccounts?.base ?? getAssociatedTokenAddressSync(tokens.baseMint, executor, true, tokens.baseTokenProgram),
      executorQuoteAccount: executorAccounts?.quote ?? getAssociatedTokenAddressSync(tokens.quoteMint, executor, true, tokens.quoteTokenProgram),
      treasuryBaseAccount: getAssociatedTokenAddressSync(tokens.baseMint, treasury, true, tokens.baseTokenProgram),
      treasuryQuoteAccount: getAssociatedTokenAddressSync(tokens.quoteMint, treasury, true, tokens.quoteTokenProgram),
      duskEventAuthority: deriveEventAuthorityAddress(this.duskProgramId)[0], instructionsSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
      duskProgram: this.duskProgramId, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId,
    }).remainingAccounts([...swapAccounts, ...tokens.oracleAccounts, ...this.hookAccounts(market, a.order, owner, tokens)])
      .instruction();
  }

  /** `executeInstruction` with a 1.4M compute-unit limit and a 256 KiB heap
   * frame, as a legacy message when it fits and otherwise as a v0 message
   * loading accounts from `lookupTables` (`feeOrderLookupTablePlan` prepares
   * one). A reinvest on a market with hLP capital needs a table. Throws
   * `DuskTransactionSizeError` when neither form fits. */
  async executeVersionedTransaction(order: PublicKey, executor: PublicKey, options: {
    recentBlockhash: string;
    lookupTables?: readonly AddressLookupTableAccount[];
    computeUnitPrice?: number | bigint;
    executorAccounts?: { base: PublicKey; quote: PublicKey };
  }): Promise<VersionedTransaction> {
    const instructions = [
      ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }),
      ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }),
      await this.executeInstruction(order, executor, options.executorAccounts),
    ];
    if (options.computeUnitPrice !== undefined)
      instructions.unshift(ComputeBudgetProgram.setComputeUnitPrice({ microLamports: options.computeUnitPrice }));
    const message = new TransactionMessage({ payerKey: executor, recentBlockhash: options.recentBlockhash, instructions });
    const legacy = message.compileToLegacyMessage();
    if (serializedTransactionSize(legacy) <= PACKET_DATA_SIZE) return new VersionedTransaction(legacy);
    const v0 = message.compileToV0Message([...options.lookupTables ?? []]);
    const size = serializedTransactionSize(v0);
    if (size > PACKET_DATA_SIZE) throw new DuskTransactionSizeError(size);
    return new VersionedTransaction(v0);
  }
}

/** A lookup table for a keeper's fee-order executions: the accounts of an
 * execute instruction but its signer, so later executions on the same market
 * reuse the shared ones. Submit the create and extend instructions, pay the
 * table's rent, and wait one slot before using it. */
export function feeOrderLookupTablePlan(params: {
  payer: PublicKey;
  recentSlot: number;
  executeInstruction: TransactionInstruction;
}) {
  return marketCreationLookupTablePlan({ payer: params.payer, recentSlot: params.recentSlot,
    initializeMarketInstruction: params.executeInstruction });
}
