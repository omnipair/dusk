import type { Program } from "@coral-xyz/anchor";
import { PublicKey, SystemProgram, Transaction, SYSVAR_INSTRUCTIONS_PUBKEY, type AccountMeta } from "@solana/web3.js";
import { createAssociatedTokenAccountIdempotentInstruction, getAssociatedTokenAddressSync, TOKEN_2022_PROGRAM_ID, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import { address, type AddressLike } from "./address.js";
import { deriveFutarchyAuthorityAddress, deriveJuniorMintAddress, deriveJuniorCohortAddress, deriveJuniorExitAddress, deriveYieldAccountAddress, deriveTokenMetadataAddress, TOKEN_METADATA_PROGRAM_ID } from "./constants.js";
import { integerBN, type IntegerLike } from "./parameters.js";
import { computeBudgetInstructions } from "./compute-budget.js";
import { oracleComputeBudgetInstructions, oracleReadAccounts } from "./oracle.js";
import { DuskWrite } from "./write.js";
import { assertCurrentMarketLayout } from "./market-layout.js";
import type { Dusk as DuskIdl } from "./types_v2.js";

export type TrancheAction =
  | { kind: "enter"; seniorAmount: IntegerLike; minimumJunior: IntegerLike }
  | { kind: "requestExit"; juniorAmount: IntegerLike }
  | { kind: "convertExit"; minimumSenior: IntegerLike }
  | { kind: "cancelExit" };

/** srLP/jrLP builders. Conversion changes ownership of existing pool capital;
 * redeeming cash is a separate ordinary-LP withdrawal. Builders never submit. */
export class DuskTranches {
  readonly write: DuskWrite;
  constructor(readonly program: Program<DuskIdl>) { this.write = new DuskWrite(program); }

  // Throws DuskUnsupportedMarketLayoutError for a market at any other layout.
  private async marketState(market: PublicKey) {
    return assertCurrentMarketLayout(await this.program.account.market.fetch(market));
  }

  /** A retired receipt has zero principal but can still own earned income. */
  async burnRetired(params: { market: AddressLike; owner: AddressLike; retiredMint: AddressLike; amount: IntegerLike }) {
    const market = address(params.market), owner = address(params.owner), retiredMint = address(params.retiredMint);
    const state = await this.marketState(market);
    if (retiredMint.equals(state.juniorMint)) throw new Error("Cannot burn an active generation through the retired-receipt path");
    const exitAddress = deriveJuniorExitAddress(market, owner, retiredMint, this.program.programId)[0];
    const exitState = await this.program.account.juniorExitAccount.fetchNullable(exitAddress);
    const instruction = await this.write.instruction("burnRetiredJunior", { amount: integerBN(params.amount, "amount") }, { accounts: {
      market, owner, retiredMint, cohort: deriveJuniorCohortAddress(market, retiredMint, this.program.programId)[0],
      ownerJunior: getAssociatedTokenAddressSync(retiredMint, owner, true, TOKEN_2022_PROGRAM_ID),
      baseYield: deriveYieldAccountAddress(market, owner, retiredMint, state.baseSide.assetMint, "junior", this.program.programId)[0],
      quoteYield: deriveYieldAccountAddress(market, owner, retiredMint, state.quoteSide.assetMint, "junior", this.program.programId)[0],
      exit: exitState ? exitAddress : null, token2022Program: TOKEN_2022_PROGRAM_ID,
    } });
    return { instruction, transaction: new Transaction().add(instruction) };
  }

  async fundSeed(params: { market: AddressLike; asset: "base" | "quote"; remainingAccounts?: AccountMeta[] }) {
    const market = address(params.market);
    const state = await this.marketState(market);
    const side = params.asset === "base" ? state.baseSide : state.quoteSide;
    const instruction = await this.write.instruction("fundJuniorSeed", undefined, { accounts: {
      market, futarchyAuthority: deriveFutarchyAuthorityAddress(this.program.programId)[0],
      assetMint: side.assetMint, reserveVault: side.reserveVault,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
    }, remainingAccounts: params.remainingAccounts });
    return { instruction, transaction: new Transaction().add(instruction) };
  }

  async compoundSeed(params: { market: AddressLike }) {
    const market = address(params.market);
    const state = await this.marketState(market);
    const policy = state.oracle.policy;
    // Beside hLP vaults the compound takes the hLP prefix and then the
    // Token-2022 program, so it settles a pending vault residual before and
    // after itself; without them the program refuses it until a swap.
    const prefix = await this.write.hlpRemainingAccounts(market, state);
    const token2022: AccountMeta[] = prefix.length > 0
      ? [{ pubkey: TOKEN_2022_PROGRAM_ID, isSigner: false, isWritable: false }]
      : [];
    const instruction = await this.write.instruction("compoundJuniorSeed", undefined, {
      accounts: { market, juniorMint: state.juniorMint },
      remainingAccounts: [...prefix, ...token2022, ...oracleReadAccounts(policy)],
    });
    return {
      instruction,
      // The default 200,000 units leave a native market little room.
      transaction: new Transaction().add(...computeBudgetInstructions("liquidity", state), instruction),
    };
  }

  /** Junior receipt metadata is derived on-chain from the market's srLP
   * metadata: "Senior LP" becomes "Junior LP" (or "srLP" "jrLP"), the "sr"
   * symbol prefix "jr", and the URI stays. */
  async initialize(params: { market: AddressLike; payer: AddressLike }) {
    const market = address(params.market), payer = address(params.payer);
    const state = await this.marketState(market);
    const first = state.juniorMint.equals(PublicKey.default);
    const backing = BigInt(state.tranches.juniorReserveShares.toString());
    const receipts = BigInt(state.tranches.juniorReceiptSupply.toString());
    const openingBacking = 1_000n - BigInt(state.tranches.openingReceiptPadding);
    // The program's `TrancheCapital::archivable`: a hollow generation, backing
    // per receipt at most 0.1% of its opening value, or a receipt price,
    // measured against the opening, at which the whole pool would pass the
    // u64 receipt supply.
    const hollow = () => backing * 1_000_000n <= receipts * openingBacking
      || receipts * BigInt(state.baseSide.shares.srlpSupply.toString()) * openingBacking
        > 0xffff_ffff_ffff_ffffn * backing * 1_000n;
    if (!first && (receipts === 0n || !hollow())) {
      throw new Error("Current junior capital exceeds the archive threshold");
    }
    const generation = BigInt(state.tranches.generation.toString()) + (first ? 0n : 1n);
    const juniorMint = deriveJuniorMintAddress(market, generation, this.program.programId)[0];
    const cohort = deriveJuniorCohortAddress(market, juniorMint, this.program.programId)[0];
    const policy = first ? undefined : state.oracle.policy;
    const initialize = await this.write.instruction("initializeJunior", {
      generation: integerBN(generation, "generation"),
    }, { accounts: {
      payer, market, juniorMint, cohort, futarchyAuthority: deriveFutarchyAuthorityAddress(this.program.programId)[0],
      tokenMetadata: deriveTokenMetadataAddress(juniorMint)[0],
      srlpTokenMetadata: deriveTokenMetadataAddress(state.srlpMint)[0], sysvarInstructions: SYSVAR_INSTRUCTIONS_PUBKEY, tokenMetadataProgram: TOKEN_METADATA_PROGRAM_ID,
      previousCohort: first ? null : deriveJuniorCohortAddress(market, state.juniorMint, this.program.programId)[0],
      token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
    },
    // The archive redeems junior's srLP; beside hLP vaults it takes the hLP
    // prefix to settle a pending vault residual first.
    remainingAccounts: first ? undefined : await this.write.hlpRemainingAccounts(market, state),
    oraclePolicy: policy });
    const hook = await this.write.initializeLpTransferHookInstruction({ payer, market, lpMint: juniorMint, tokenKind: "junior" });
    // The archive's redemption is an srLP exit (and may rebuild the vaults
    // twice): it takes an exit's budget.
    const budget = first ? [] : computeBudgetInstructions("liquidity", state);
    const instructions = [...budget, initialize, hook];
    return { juniorMint, cohort, generation, instructions, transaction: new Transaction().add(...instructions) };
  }

  async convert(params: { market: AddressLike; owner: AddressLike; action: TrancheAction }) {
    const market = address(params.market), owner = address(params.owner);
    const state = await this.marketState(market);
    if (state.juniorMint.equals(PublicKey.default)) throw new Error("Initialize the junior mint first");
    const seniorMint = state.srlpMint, juniorMint = state.juniorMint;
    const ownerSenior = getAssociatedTokenAddressSync(seniorMint, owner, true, TOKEN_2022_PROGRAM_ID);
    const ownerJunior = getAssociatedTokenAddressSync(juniorMint, owner, true, TOKEN_2022_PROGRAM_ID);
    const exit = deriveJuniorExitAddress(market, owner, juniorMint, this.program.programId)[0];
    const action = params.action.kind === "enter"
      ? { enter: { seniorAmount: integerBN(params.action.seniorAmount, "seniorAmount"), minimumJunior: integerBN(params.action.minimumJunior, "minimumJunior") } }
      : params.action.kind === "requestExit"
        ? { requestExit: { juniorAmount: integerBN(params.action.juniorAmount, "juniorAmount") } }
        : params.action.kind === "convertExit"
          ? { convertExit: { minimumSenior: integerBN(params.action.minimumSenior, "minimumSenior") } }
          : { cancelExit: {} };
    const policy = params.action.kind === "convertExit" ? state.oracle.policy : undefined;
    const ix = await this.write.instruction("convertTranche", action, { accounts: {
      owner, market, seniorMint, juniorMint, ownerSenior, ownerJunior, exit,
      seniorBaseYield: deriveYieldAccountAddress(market, owner, seniorMint, state.baseSide.assetMint, "srlp", this.program.programId)[0],
      seniorQuoteYield: deriveYieldAccountAddress(market, owner, seniorMint, state.quoteSide.assetMint, "srlp", this.program.programId)[0],
      juniorBaseYield: deriveYieldAccountAddress(market, owner, juniorMint, state.baseSide.assetMint, "junior", this.program.programId)[0],
      juniorQuoteYield: deriveYieldAccountAddress(market, owner, juniorMint, state.quoteSide.assetMint, "junior", this.program.programId)[0],
      token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
    }, oraclePolicy: policy });
    const instructions = [
      ...oracleComputeBudgetInstructions(policy),
      createAssociatedTokenAccountIdempotentInstruction(owner, ownerSenior, owner, seniorMint, TOKEN_2022_PROGRAM_ID),
      createAssociatedTokenAccountIdempotentInstruction(owner, ownerJunior, owner, juniorMint, TOKEN_2022_PROGRAM_ID), ix,
    ];
    return { instructions, transaction: new Transaction().add(...instructions), exit, seniorMint, juniorMint };
  }
}
