import { quoteProtocolAuction } from "../packages/dusk-sdk/src/protocol-auctions.js";
import { quoteReferralInterestShareWithCarry } from "../packages/dusk-sdk/src/referral.js";
import { claimableInterest, interestGrowthIndexQ64, marketInterestLedger, quoteProtocolInterestShare } from "../packages/dusk-sdk/src/interest-accounting.js";
import { oracleComputeBudgetInstructions, type OraclePolicyInput } from "../packages/dusk-sdk/src/oracle.js";
import assert from "node:assert/strict";
import { createHash } from "crypto";
import * as fs from "fs";
import * as path from "path";
import { fileURLToPath } from "url";
import anchor from "@coral-xyz/anchor";
import {
  ACCOUNT_SIZE,
  AccountState,
  createUpdateDefaultAccountStateInstruction,
  calculateEpochFee,
  getTransferFeeConfig,
  getTransferFeeAmount,
  createBurnCheckedInstruction,
  createCloseAccountInstruction,
  createAmountToUiAmountInstruction,
  createInitializeGroupPointerInstruction,
  createInitializeGroupMemberPointerInstruction,
  createInitializeInterestBearingMintInstruction,
  createInitializeScaledUiAmountConfigInstruction,
  createUpdateMultiplierDataInstruction,
  createUpdateRateInterestBearingMintInstruction,
  tokenGroupInitializeGroupWithRentTransfer,
  tokenGroupMemberInitializeWithRentTransfer,
  createAccount,
  createAssociatedTokenAccountIdempotentInstruction,
  createInitializeAccount3Instruction,
  createInitializeMintInstruction,
  createPauseInstruction,
  createResumeInstruction,
  createInitializeTransferFeeConfigInstruction,
  createSetTransferFeeInstruction,
  createMint,
  freezeAccount,
  thawAccount,
  createTransferCheckedWithTransferHookInstruction,
  createTransferCheckedInstruction,
  ExtensionType,
  getAccount,
  unpackAccount,
  getAssociatedTokenAddressSync,
  getMint,
  getMintLen,
  getTransferHook,
  mintTo,
  NATIVE_MINT,
  TOKEN_2022_PROGRAM_ID,
  TOKEN_PROGRAM_ID,
  createInitializeTransferHookInstruction,
  createBurnInstruction,
  createUpdateTransferHookInstruction,
} from "@solana/spl-token";
import {
  AddressLookupTableAccount,
  ComputeBudgetProgram,
  Keypair,
  LAMPORTS_PER_SOL,
  PACKET_DATA_SIZE,
  PublicKey,
  SystemProgram,
  SYSVAR_INSTRUCTIONS_PUBKEY,
  Transaction,
  TransactionInstruction,
  TransactionMessage,
  VersionedTransaction,
} from "@solana/web3.js";
import { expect } from "chai";
import { ComputeBudget, FailedTransactionMetadata, FeatureSet, LiteSVM } from "./utils/litesvm/index.js";
import {
  DEFAULT_PROTOCOL_REVENUE_SHARE_BPS,
  MARKET_LAYOUT_VERSION,
  MIN_AMOUNT_DECIMALS,
  buildLpTransferHookAccountMetas,
  buildLpTransferHookValidationAccountData,
  buildYieldTransferHookValidationAccountData,
  deriveFutarchyAuthorityAddress,
  deriveHlpSrlpVaultAddress,
  deriveMarketAddress,
  deriveMarketCollateralVaultAddress,
  deriveMarketReserveVaultAddress,
  deriveReferralAccrualAddress,
  deriveReferralPartnerAddress,
  deriveBorrowPositionAddress,
  deriveLeveragePositionAddress,
  deriveYieldAccountAddress,
  deriveYieldTransferHookValidationAddress,
  deriveHlpCohortAddress,
  deriveTokenMetadataAddress,
  deriveOperatorProposalAddress,
  PRICE_SCALE,
  TOKEN_METADATA_PROGRAM_ID,
} from "../packages/dusk-sdk/src/constants.js";
import {
  decodePreviewAddLiquidityReturnData,
  decodePreviewBorrowCapacityReturnData,
  decodePreviewBorrowPositionReturnData,
  decodePreviewBorrowPositionCapacityReturnData,
  decodePreviewHlpOrderTriggerReturnData,
  decodePreviewHlpDepositCapacityReturnData,
  decodePreviewMarketReturnData,
  decodePreviewSwapReturnData,
} from "../packages/dusk-sdk/src/preview.js";
import { createDuskProgram } from "../packages/dusk-sdk/src/program.js";
import { DuskHlpLiquidations, hlpSpotPosition } from "../packages/dusk-sdk/src/hlp-liquidation-client.js";
import { DuskHlpExits } from "../packages/dusk-sdk/src/hlp-exit-unblock.js";
import { createLeverageDelegateProgram } from "../packages/dusk-sdk/src/delegate.js";
import { DuskProtectionOrders } from "../packages/dusk-sdk/src/protection.js";
import { DuskFeeOrders, FEE_ORDER_ACTION, deriveFeeOrderAddress, feeOrderLookupTablePlan } from "../packages/dusk-sdk/src/fee-orders.js";
import { DuskTranches } from "../packages/dusk-sdk/src/tranche-client.js";
import { DuskYield } from "../packages/dusk-sdk/src/yield-client.js";
import { DuskLiquidations } from "../packages/dusk-sdk/src/liquidation-client.js";
import { DuskOperator } from "../packages/dusk-sdk/src/operator-client.js";
import { dailyHlpFundingLimitParameterUpdate, riskLimitsParameterUpdate, feeParameterUpdate, irmParameterUpdate, concentrationParameterUpdate, emaHalfLivesParameterUpdate, centerControllerParameterUpdate, trancheParameterUpdate } from "../packages/dusk-sdk/src/parameters.js";
import { DuskWrite } from "../packages/dusk-sdk/src/write.js";
import { marketParamsHash } from "../packages/dusk-sdk/src/market-bootstrap.js";
import { marketCreationLookupTablePlan, marketCreationV0Transaction, operatorChangeV0Transaction } from "../packages/dusk-sdk/src/market-launch.js";
import { DuskGet } from "../packages/dusk-sdk/src/get.js";
import { grossLiquidationPayment } from "../packages/dusk-sdk/src/liquidation.js";
import { transferFeeNotice, transferInverseFee } from "../packages/dusk-sdk/src/transfer-fees.js";
import { honorHeapFrameRequests, LiteSVMConnection } from "./utils/litesvm-connection.js";
import { Metadata } from "@metaplex-foundation/mpl-token-metadata";
import {
  assertRequiredSwapComputeScenarios,
  type DepthRefillComputeScenario,
  getCoverageReport,
  LITESVM_COMPUTE_UNIT_LIMIT,
  recordDepthRefillComputeScenario,
  recordExternalTransferHookComputeUnits,
  recordPricedComputeScenario,
  recordSwapComputeScenario,
  recordTransactionComputeUnits,
  trackV2Instruction,
} from "./utils/instruction-coverage.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const { AnchorProvider, BN, Program, Wallet } = anchor;
const DUSK_TEST_BINARY = process.env.DUSK_TEST_BINARY ?? path.join(__dirname, "../target/deploy/dusk.so");
const DUSK_PROGRAM_ID = new PublicKey("Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr");
const LEVERAGE_DELEGATE_PROGRAM_ID = new PublicKey(
  "DeLeg2Ls6rAdG8z3tgt8u8XKJh3La96zVFX2GFYaRsim"
);
const OPERATOR_ADAPTER_PROGRAM_ID = new PublicKey("AJZgAHa6yfsoLbJk3jzqj6dPcnei5Pb7heRMGWrZu1fQ");
const REFERRAL_TRANSFER_HOOK_PROGRAM_ID = new PublicKey(
  "noopb9bkMVfRPU8AsbpTUg8AQkHtKwMYZiFUjNRtMmV"
);
const idl = JSON.parse(
  fs.readFileSync(path.join(__dirname, "../target/idl/dusk.json"), "utf-8")
);
const leverageDelegateIdl = JSON.parse(
  fs.readFileSync(path.join(__dirname, "../target/idl/leverage_delegate.json"), "utf-8")
);
const accountCoder = new anchor.BorshAccountsCoder(idl);
// Guardians the futarchy authority fixture lists; LiteSVM accepts their
// signatures unchecked.
const FIRST_GUARDIAN = new PublicKey(
  "3YL87sTCrHMB6DYKorE9CCN4dL45kZPahoREcMLDY6QV"
);
const SECOND_GUARDIAN = Keypair.generate().publicKey;
const BPF_LOADER_UPGRADEABLE_PROGRAM_ID = new PublicKey(
  "BPFLoaderUpgradeab1e11111111111111111111111"
);
const LEVERAGE_COLLATERAL_VAULT_SEED = Buffer.from("leverage_collateral");
const LEVERAGE_DELEGATION_SEED = Buffer.from("leverage_delegation_v2");
const LEVERAGE_ORDER_SEED = Buffer.from("leverage_order");
const LEVERAGE_DELEGATE_CLOSE = 1;
const ORDER_KIND_TAKE_PROFIT = 1;
const ORDER_KIND_STOP_LOSS = 2;
// Program minimum base fee of a concentrated curve (`MIN_CONCENTRATED_SWAP_FEE_BPS`).
const MIN_CONCENTRATED_SWAP_FEE_BPS = 1;
const FEATURE_PROGRAM_ID = new PublicKey(
  "Feature111111111111111111111111111111111111"
);
// LiteSVM issues #396 / PR #352: stricter ABI/runtime validation narrows the
// native JIT corruption surface but does not eliminate it for Dusk's x86-64
// path. CI therefore executes this suite on ARM64, where LiteSVM uses the SBF
// interpreter. Preserve LiteSVM's default feature snapshot instead of enabling
// unrelated future features, then rebuild the runtime around this addition.
const STRICT_RUNTIME_FEATURE = new PublicKey(
  "Eoh7e1sDqtyPtuiWAhBNSJinvtJWTTDgeUMRi3RF8zWS"
).toBytes();

function createLiteSvm(computeBudget: ComputeBudget): LiteSVM {
  const svm = new LiteSVM();
  const featureSet = new FeatureSet();
  let defaultFeatureCount = 0;
  for (const featureId of featureSet.getInactiveFeatures()) {
    const featureAccount = svm.getAccount(new PublicKey(featureId));
    if (
      featureAccount?.owner.equals(FEATURE_PROGRAM_ID) &&
      featureAccount.data.length === 9 &&
      featureAccount.data[0] === 1
    ) {
      featureSet.activate(
        featureId,
        Buffer.from(featureAccount.data).readBigUInt64LE(1)
      );
      defaultFeatureCount += 1;
    }
  }
  featureSet.activate(STRICT_RUNTIME_FEATURE, 0n);
  if (
    defaultFeatureCount !== 258 ||
    featureSet.getActiveFeaturesCount() !== 259 ||
    !featureSet.isActive(STRICT_RUNTIME_FEATURE) ||
    featureSet.activatedSlot(STRICT_RUNTIME_FEATURE) !== 0n
  ) {
    throw new Error(
      `LiteSVM stricter ABI/runtime constraints must be active for deterministic tests (default features ${defaultFeatureCount}, active ${featureSet.getActiveFeaturesCount()})`
    );
  }
  return honorHeapFrameRequests(svm
    .withFeatureSet(featureSet)
    .withComputeBudget(computeBudget)
    .withBuiltins()
    .withDefaultPrograms()
    .withPrecompiles(), computeBudget);
}

/**
 * A keypair fixed by its label. The program re-derives the leverage position
 * and the leverage collateral vault with a bump search, at 1,500 CU per
 * attempt, so a leverage compute scenario measured over random keys changes
 * cost from run to run. Every key those addresses depend on comes from here:
 * the payer, which creates each market and owns each position, and in those
 * scenarios the market's asset mints, its oracle policy keys and the position
 * ID. Other fixtures keep random keys.
 */
function fixedKeypair(label: string): Keypair {
  return Keypair.fromSeed(createHash("sha256").update(`dusk-litesvm:${label}`).digest());
}

function deriveLeverageCollateralVaultAddress(
  market: PublicKey,
  collateralMint: PublicKey
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [LEVERAGE_COLLATERAL_VAULT_SEED, market.toBuffer(), collateralMint.toBuffer()],
    DUSK_PROGRAM_ID
  );
}

function deriveLeverageDelegationAddress(position: PublicKey): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [LEVERAGE_DELEGATION_SEED, position.toBuffer()],
    DUSK_PROGRAM_ID
  );
}

function deriveLeverageOrderAddress(
  position: PublicKey,
  owner: PublicKey,
  orderId: anchor.BN
): [PublicKey, number] {
  return PublicKey.findProgramAddressSync(
    [
      LEVERAGE_ORDER_SEED,
      position.toBuffer(),
      owner.toBuffer(),
      orderId.toArrayLike(Buffer, "le", 8),
    ],
    LEVERAGE_DELEGATE_PROGRAM_ID
  );
}

function leverageDelegateProgramPath() {
  const programPath = path.join(__dirname, "../target/deploy/leverage_delegate.so");
  if (!fs.existsSync(programPath)) {
    throw new Error(
      `Leverage delegate program file not found at ${programPath}. Run anchor build -p leverage_delegate.`
    );
  }
  return programPath;
}

function marketConfig() {
  return {
    swapFeeBps: 30,
    divergenceFeeShareCapBps: 0,
    volatilityFeeShareCapBps: 0,
    targetHlpLeverageBps: 20_000,
    settlementDivergenceBps: 500,
    emaHalfLifeMs: new BN(60_000),
    directionalEmaHalfLifeMs: new BN(60_000),
    curveDepthEmaHalfLifeMs: new BN(60_000),
    reserved: [0, 0],
    globalHealthContributionCapBps: 15_000,
    amm: {
      peakAmplificationNad: new BN("1000000000"),
      coreHalfWidthBps: 0,
      fadeWidthBps: 0,
      centerEmaHalfLifeMs: new BN(60_000),
      volatilityHalfLifeMs: new BN(60_000),
      adjustmentStepNad: new BN(1_000_000),
      volatilityShockCapNad: new BN(0),
      volatilityCapNad: new BN(0),
      divergenceFeeCoefficientNad: new BN(0),
      volatilityFeeCoefficientNad: new BN(0),
      reserved: [0, 0, 0],
      launchFeeStartBps: 0,
      launchFeeDurationSeconds: new BN(0),
      launchFeeDecayMode: 0,
      launchMarketPriceStepBps: 0,
      launchMarketNumberOfPeriods: 0,
      launchMarketReductionFactorBps: 0,
      launchRateLimitAsset: 0,
      launchRateLimitReferenceNad: new BN(0),
      launchRateLimitIncrementBps: 0,
      launchRateLimitMaxFeeBps: 0,
      launchRateLimitDurationSeconds: new BN(0),
    },
    irm: {
      lowerSignalNad: new BN(50_000_000),
      upperSignalNad: new BN(62_500_000),
      lowerUtilizationBps: 7_500,
      upperUtilizationBps: 8_000,
      halfLifeMs: new BN(14 * 24 * 60 * 60 * 1000),
      initialAprNad: new BN(40_000_000),
    },
    startTime: new BN(0),
  };
}

describe("Omnipair V2 (Dusk) final model smoke", () => {
  let svm: LiteSVM;
  let connection: LiteSVMConnection;
  let payer: Keypair;
  let program: any;
  let leverageDelegateProgram: any;
  let teamTreasury: PublicKey;
  let teamTreasuryWsolAccount: PublicKey;
  let futarchyAuthority: PublicKey;
  const expectRepaymentVaultClosed = (
    vault: PublicKey, tx?: Transaction | VersionedTransaction, tokenProgram = TOKEN_PROGRAM_ID,
    lookup?: AddressLookupTableAccount,
  ) => {
    expect(svm.getAccount(vault), "eligible repayment vault must close").to.equal(null);
    if (!tx) return;
    const signature = tx instanceof VersionedTransaction ? tx.signatures[0] : tx.signature!;
    const keys = tx instanceof VersionedTransaction
      ? tx.message.getAccountKeys({ addressLookupTableAccounts: lookup ? [lookup] : [] })
      : tx.compileMessage().getAccountKeys();
    const metadata = svm.getTransaction(signature)! as any;
    const closes = metadata.innerInstructions().flat().map((inner: any) => inner.instruction()).filter((ix: any) =>
      keys.get(ix.programIdIndex())!.equals(tokenProgram) && Buffer.from(ix.data()).equals(Buffer.from([9]))
      && keys.get(ix.accounts()[0])!.equals(vault));
    expect(closes).to.have.length(1);
    expect(keys.get(closes[0].accounts()[1])!.equals(payer.publicKey), "refund rent to the session buyer").to.equal(true);
  };

  const expectWithheldFeeVault = async (vault: PublicKey) => {
    const account = await getAccount(connection as any, vault, undefined, TOKEN_2022_PROGRAM_ID);
    expect(account.amount).to.equal(0n);
    expect((getTransferFeeAmount(account)?.withheldAmount ?? 0n) > 0n).to.equal(true);
  };

  before(async () => {
    const computeBudget = new ComputeBudget();
    computeBudget.computeUnitLimit = LITESVM_COMPUTE_UNIT_LIMIT;
    // Keep LiteSVM's cluster-default 32 KiB heap. A path that needs a larger
    // frame must request it in its transaction so the request and its CU are
    // visible in the named measurement instead of being granted globally;
    // `honorHeapFrameRequests` applies each request to its own transaction.
    svm = createLiteSvm(computeBudget);
    svm.warpToSlot(432_001n); // Allow mature floor fixtures from the first test.
    const programPath = DUSK_TEST_BINARY;
    if (!fs.existsSync(programPath)) {
      throw new Error(`Program file not found at ${programPath}`);
    }
    svm.addProgramFromFile(DUSK_PROGRAM_ID, programPath);
    svm.addProgramFromFile(LEVERAGE_DELEGATE_PROGRAM_ID, leverageDelegateProgramPath());
    svm.addProgramFromFile(
      REFERRAL_TRANSFER_HOOK_PROGRAM_ID,
      path.join(__dirname, "../target/deploy/referral_transfer_hook.so")
    );
    svm.addProgramFromFile(
      TOKEN_METADATA_PROGRAM_ID,
      process.env.DUSK_REAL_METADATA_PROGRAM ?? path.join(__dirname, "../target/deploy/token_metadata_fixture.so")
    );
    svm.addProgramFromFile(OPERATOR_ADAPTER_PROGRAM_ID, path.join(__dirname, "../target/deploy/operator_adapter.so"));
    connection = new LiteSVMConnection(svm);

    payer = fixedKeypair("payer");
    // Cover accumulated rent and creation fees for the suite's market fixtures.
    await connection.requestAirdrop(payer.publicKey, 100 * LAMPORTS_PER_SOL);
    const provider = new AnchorProvider(connection as any, new Wallet(payer) as any, {});
    program = new Program({ ...idl, accounts: [] } as any, provider as any);
    leverageDelegateProgram = new Program(
      { ...leverageDelegateIdl, accounts: [] } as any,
      provider as any
    );

    teamTreasury = Keypair.generate().publicKey;
    const teamTreasuryWsol = Keypair.generate();
    teamTreasuryWsolAccount = teamTreasuryWsol.publicKey;
    await connection.sendTransaction(
      new Transaction().add(
        SystemProgram.createAccount({
          fromPubkey: payer.publicKey,
          newAccountPubkey: teamTreasuryWsolAccount,
          lamports: await connection.getMinimumBalanceForRentExemption(ACCOUNT_SIZE),
          space: ACCOUNT_SIZE,
          programId: TOKEN_PROGRAM_ID,
        }),
        createInitializeAccount3Instruction(
          teamTreasuryWsolAccount,
          NATIVE_MINT,
          teamTreasury,
          TOKEN_PROGRAM_ID
        )
      ),
      [payer, teamTreasuryWsol]
    );

    await seedFutarchyAuthority();
  });

  after(() => {
    getCoverageReport();
    if (process.env.DUSK_REQUIRE_COMPLETE_CU_BASELINE === "1") {
      assertRequiredSwapComputeScenarios();
    }
  });

  beforeEach(async () => {
    svm.expireBlockhash();
    await resetFutarchyDefaults();
  });

  async function seedFutarchyAuthority(treasury = Keypair.generate().publicKey) {
    const [authority, bump] = deriveFutarchyAuthorityAddress();
    futarchyAuthority = authority;
    // Each lane's treasury is its revenue wallet: the fee lane pays
    // the futarchy treasury and the buyback lane pays the buybacks vault.
    const auctionConfig = (laneTreasury: PublicKey) => ({
      accepted_mint: NATIVE_MINT,
      recipients: {
        treasury: laneTreasury,
        staking_vault: payer.publicKey,
        treasury_bps: 10_000,
        staking_vault_bps: 0,
      },
    });
    const data = await accountCoder.encode("FutarchyAuthority", {
      version: 1,
      authority: payer.publicKey,
      recipients: {
        futarchy_treasury: treasury,
        buybacks_vault: payer.publicKey,
        team_treasury: teamTreasury,
      },
      revenue_share: {
        swap_bps: 0,
        interest_bps: 0,
      },
      max_referral_interest_share_bps: 5_000,
      protocol_auction_split: {
        fee_auction_bps: 10_000,
        buyback_auction_bps: 0,
      },
      fee_auction: auctionConfig(treasury),
      buyback_auction: auctionConfig(payer.publicKey),
      global_reduce_only: false,
      bump,
      guardians: { keys: [FIRST_GUARDIAN, ...Array(4).fill(PublicKey.default)] },
      // No emergency ceiling. Markets still inherit the 10% burst.
      outflow_cap_bps: 0,
    });
    svm.setAccount(futarchyAuthority, {
      lamports: Number(svm.minimumBalanceForRentExemption(BigInt(data.length))),
      data: new Uint8Array(data),
      owner: DUSK_PROGRAM_ID,
      executable: false,
      rentEpoch: 0,
    });
  }

  async function resetFutarchyDefaults() {
    await seedFutarchyAuthority();
  }

  async function initializeYieldAccounts(
    fixture: {
      market: PublicKey;
      srlpMint: PublicKey;
      baseHlpMint: PublicKey;
      quoteHlpMint: PublicKey;
      baseMint: PublicKey;
      quoteMint: PublicKey;
    },
    owner: PublicKey,
    lpMint: PublicKey,
    tokenKind: "srlp" | "hlp",
    forceProgramReentry = false,
    retiredCohort?: PublicKey,
  ) {
    const baseYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      owner,
      lpMint,
      fixture.baseMint,
      tokenKind
    )[0];
    const quoteYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      owner,
      lpMint,
      fixture.quoteMint,
      tokenKind
    )[0];
    const yieldAccountDefinition = idl.accounts.find(
      (account: { name: string }) => account.name === "YieldAccount"
    );
    expect(yieldAccountDefinition).to.not.equal(undefined);
    const expectedSize = accountCoder.size("YieldAccount");
    const discriminator = Buffer.from(yieldAccountDefinition.discriminator);
    const yieldAccountsReady = [baseYieldAccount, quoteYieldAccount].every((address) => {
      const account = svm.getAccount(address);
      return (
        account !== null &&
        account.owner.equals(DUSK_PROGRAM_ID) &&
        account.data.length === expectedSize &&
        Buffer.from(account.data.subarray(0, discriminator.length)).equals(discriminator)
      );
    });
    if (yieldAccountsReady && !forceProgramReentry) {
      return { baseYieldAccount, quoteYieldAccount };
    }
    const tx = await program.methods
      .initializeYieldAccounts({
        owner,
        tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} },
      })
      .accounts({
        payer: payer.publicKey,
        market: fixture.market,
        lpMint,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        baseYieldAccount,
        quoteYieldAccount,
        systemProgram: SystemProgram.programId,
      })
      .remainingAccounts(retiredCohort
        ? [{ pubkey: retiredCohort, isSigner: false, isWritable: false }]
        : [])
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("initializeYieldAccounts");
    return { baseYieldAccount, quoteYieldAccount };
  }

  async function initializeLpTransferHook(
    fixture: { market: PublicKey },
    lpMint: PublicKey,
  ) {
    const validationAccount = deriveYieldTransferHookValidationAddress(lpMint)[0];
    const marketState = accountCoder.decode(
      "Market", Buffer.from(svm.getAccount(fixture.market)!.data)
    ) as any;
    const isHlp = !lpMint.equals(marketState.srlp_mint);
    const tx = await program.methods
      .initializeLpTransferHook()
      .accounts({
        payer: payer.publicKey,
        market: fixture.market,
        lpMint,
        validationAccount,
        systemProgram: SystemProgram.programId,
      })
      .remainingAccounts(isHlp
        ? [{ pubkey: deriveHlpCohortAddress(fixture.market, lpMint)[0], isSigner: false, isWritable: true }]
        : [])
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("initializeLpTransferHook");
    return validationAccount;
  }

  async function createHookedLpMint(
    authority: PublicKey,
    decimals = 6,
    mint?: Keypair,
    suffix: "srLP" | "hLP" = "hLP"
  ) {
    const mintLen = getMintLen([ExtensionType.TransferHook]);
    if (process.env.DUSK_EXPECT_PRODUCTION_MINT_SUFFIXES === "1" && !mint) {
      // Allocate a unique public test account with the production suffix, then
      // initialize it through the real Token-2022 instructions. No private key
      // is invented and transaction signature verification stays enabled.
      const random = Keypair.generate().publicKey.toBase58();
      const publicKey = new PublicKey(random.slice(0, -suffix.length) + suffix);
      svm.setAccount(publicKey, {
        lamports: await connection.getMinimumBalanceForRentExemption(mintLen),
        data: Buffer.alloc(mintLen), owner: TOKEN_2022_PROGRAM_ID, executable: false,
      });
      await connection.sendTransaction(new Transaction().add(
        createInitializeTransferHookInstruction(publicKey, PublicKey.default, DUSK_PROGRAM_ID, TOKEN_2022_PROGRAM_ID),
        createInitializeMintInstruction(publicKey, decimals, authority, null, TOKEN_2022_PROGRAM_ID),
      ), [payer]);
      return publicKey;
    }
    mint ??= Keypair.generate();
    await connection.sendTransaction(
      new Transaction().add(
        SystemProgram.createAccount({
          fromPubkey: payer.publicKey,
          newAccountPubkey: mint.publicKey,
          lamports: await connection.getMinimumBalanceForRentExemption(mintLen),
          space: mintLen,
          programId: TOKEN_2022_PROGRAM_ID,
        }),
        createInitializeTransferHookInstruction(
          mint.publicKey,
          PublicKey.default,
          DUSK_PROGRAM_ID,
          TOKEN_2022_PROGRAM_ID
        ),
        createInitializeMintInstruction(
          mint.publicKey,
          decimals,
          authority,
          null,
          TOKEN_2022_PROGRAM_ID
        )
      ),
      [payer, mint]
    );
    return mint.publicKey;
  }

  async function createDeferredHookMint(authority: PublicKey, decimals = 6, scaledUi = false) {
    const mint = Keypair.generate();
    const mintLen = getMintLen([ExtensionType.TransferHook, ...(scaledUi ? [ExtensionType.ScaledUiAmountConfig] : [])]);
    await connection.sendTransaction(
      new Transaction().add(
        SystemProgram.createAccount({
          fromPubkey: payer.publicKey,
          newAccountPubkey: mint.publicKey,
          lamports: await connection.getMinimumBalanceForRentExemption(mintLen),
          space: mintLen,
          programId: TOKEN_2022_PROGRAM_ID,
        }),
        ...(scaledUi ? [createInitializeScaledUiAmountConfigInstruction(mint.publicKey, payer.publicKey, 2, TOKEN_2022_PROGRAM_ID)] : []),
        createInitializeTransferHookInstruction(
          mint.publicKey,
          payer.publicKey,
          PublicKey.default,
          TOKEN_2022_PROGRAM_ID
        ),
        createInitializeMintInstruction(
          mint.publicKey,
          decimals,
          authority,
          null,
          TOKEN_2022_PROGRAM_ID
        )
      ),
      [payer, mint]
    );
    return mint.publicKey;
  }

  async function createTransferFeeMint(
    authority: PublicKey,
    decimals = 6,
    transferFeeBasisPoints = 100,
    maximumFee = 10_000n,
    scaledUi = false,
    feeAuthority: PublicKey | null = payer.publicKey
  ) {
    const mint = Keypair.generate();
    const mintLen = getMintLen([ExtensionType.TransferFeeConfig, ...(scaledUi ? [ExtensionType.ScaledUiAmountConfig] : [])]);
    await connection.sendTransaction(
      new Transaction().add(
        SystemProgram.createAccount({
          fromPubkey: payer.publicKey,
          newAccountPubkey: mint.publicKey,
          lamports: await connection.getMinimumBalanceForRentExemption(mintLen),
          space: mintLen,
          programId: TOKEN_2022_PROGRAM_ID,
        }),
        ...(scaledUi ? [createInitializeScaledUiAmountConfigInstruction(mint.publicKey, payer.publicKey, 2, TOKEN_2022_PROGRAM_ID)] : []),
        createInitializeTransferFeeConfigInstruction(
          mint.publicKey,
          feeAuthority,
          payer.publicKey,
          transferFeeBasisPoints,
          maximumFee,
          TOKEN_2022_PROGRAM_ID
        ),
        createInitializeMintInstruction(
          mint.publicKey,
          decimals,
          authority,
          null,
          TOKEN_2022_PROGRAM_ID
        )
      ),
      [payer, mint]
    );
    return mint.publicKey;
  }

  async function createGroupedUiAssets() {
    const base = Keypair.generate();
    const quote = Keypair.generate();
    for (const [mint, extensions, instructions] of [
      [base, [ExtensionType.GroupPointer, ExtensionType.ScaledUiAmountConfig], [
        createInitializeScaledUiAmountConfigInstruction(base.publicKey, payer.publicKey, 2, TOKEN_2022_PROGRAM_ID),
        createInitializeGroupPointerInstruction(base.publicKey, payer.publicKey, base.publicKey, TOKEN_2022_PROGRAM_ID),
      ]],
      [quote, [ExtensionType.GroupMemberPointer, ExtensionType.InterestBearingConfig], [
        createInitializeInterestBearingMintInstruction(quote.publicKey, payer.publicKey, 500, TOKEN_2022_PROGRAM_ID),
        createInitializeGroupMemberPointerInstruction(quote.publicKey, payer.publicKey, quote.publicKey, TOKEN_2022_PROGRAM_ID),
      ]],
    ] as const) {
      const space = getMintLen([...extensions]);
      await connection.sendTransaction(new Transaction().add(
        SystemProgram.createAccount({
          fromPubkey: payer.publicKey,
          newAccountPubkey: mint.publicKey,
          lamports: await connection.getMinimumBalanceForRentExemption(space),
          space,
          programId: TOKEN_2022_PROGRAM_ID,
        }),
        ...instructions,
        createInitializeMintInstruction(mint.publicKey, 6, payer.publicKey, null, TOKEN_2022_PROGRAM_ID)
      ), [payer, mint]);
    }
    await tokenGroupInitializeGroupWithRentTransfer(
      connection as any, payer, base.publicKey, payer, payer.publicKey, 10n, [], undefined, TOKEN_2022_PROGRAM_ID
    );
    await tokenGroupMemberInitializeWithRentTransfer(
      connection as any, payer, quote.publicKey, payer, base.publicKey, payer.publicKey, [], undefined, TOKEN_2022_PROGRAM_ID
    );
    return { base: base.publicKey, quote: quote.publicKey };
  }

  function eventAuthority() {
    return PublicKey.findProgramAddressSync(
      [Buffer.from("__event_authority")],
      DUSK_PROGRAM_ID
    )[0];
  }

  function cpiEvents(transaction: Transaction | VersionedTransaction, simulated?: ReturnType<typeof svm.getTransaction>): Array<{ name: string; data: any }> {
    const signature = transaction instanceof VersionedTransaction ? transaction.signatures[0] : transaction.signature;
    if (!signature) throw new Error("Transaction has no signature");
    const result = simulated ?? svm.getTransaction(signature);
    if (!result) throw new Error("LiteSVM transaction metadata was not retained");
    if (typeof (result as any).err === "function") {
      throw new Error(`Cannot decode events from failed transaction: ${(result as any).err()}`);
    }

    const eventTag = Buffer.alloc(8);
    eventTag.writeBigUInt64LE(0x1d9acb512ea545e4n);
    const accountKeys = transaction instanceof VersionedTransaction
      ? transaction.message.getAccountKeys({ addressLookupTableAccounts: transaction.message.addressTableLookups.map(l => new AddressLookupTableAccount({
        key: l.accountKey, state: AddressLookupTableAccount.deserialize(svm.getAccount(l.accountKey)!.data),
      })) }) : transaction.compileMessage().accountKeys;
    const events: Array<{ name: string; data: any }> = [];
    for (const group of (result as any).innerInstructions()) {
      for (const inner of group) {
        const instruction = inner.instruction();
        const invokedProgram = Array.isArray(accountKeys) ? accountKeys[instruction.programIdIndex()] : accountKeys.get(instruction.programIdIndex());
        const data = Buffer.from(instruction.data());
        if (
          invokedProgram?.equals(DUSK_PROGRAM_ID) &&
          data.length > eventTag.length &&
          data.subarray(0, eventTag.length).equals(eventTag)
        ) {
          const event = program.coder.events.decode(
            data.subarray(eventTag.length).toString("base64")
          );
          if (!event) throw new Error("Dusk emitted an undecodable CPI event");
          events.push(event);
        }
      }
    }
    return events;
  }

  /** Every claim the program keeps in a reserve vault, as
   * `require_reserve_custody` sums it: reserve cash, swap-fee custody, hLP
   * backing inventory, the protected recenter reserve, and booked or pending
   * protocol interest. A decoded Market side in snake case. */
  function reserveCustody(side: any): bigint {
    const b = (value: any) => BigInt(value.toString());
    return b(side.reserves.cash_reserve) + b(side.fees.swap_fee_custody_balance)
      + b(side.reserves.base_hlp_backing_inventory) + b(side.reserves.quote_hlp_backing_inventory)
      + b(side.reserves.protected_recenter_reserve) + b(side.fees.referral_interest_liability)
      + b(side.fees.interest_protocol_fee_liability) + b(side.fees.interest_buyback_fee_liability)
      + b(side.fees.ledger.protocol_pending) + b(side.reserves.parked_payout_liability);
  }

  function cpiEvent(transaction: Transaction | VersionedTransaction, name: string): any {
    const matches = cpiEvents(transaction).filter((event) => event.name === name);
    expect(matches, `${name} CPI event count`).to.have.length(1);
    return matches[0].data;
  }

  // Borrow-position state carried by lending events, as [event field, account
  // field] pairs. Indexers derive BorrowPosition accounts from these fields.
  const POSITION_TERMS_FIELDS = [
    ["globalHealthBaseContributionForQuoteDebt", "global_health_base_contribution_for_quote_debt"],
    ["globalHealthQuoteContributionForBaseDebt", "global_health_quote_contribution_for_base_debt"],
    ["baseLiquidationCfBps", "base_liquidation_cf_bps"],
    ["quoteLiquidationCfBps", "quote_liquidation_cf_bps"],
  ] as const;
  const POSITION_COLLATERAL_FIELDS = [
    ["baseCollateral", "base_collateral"],
    ["quoteCollateral", "quote_collateral"],
    ...POSITION_TERMS_FIELDS,
  ] as const;
  const POSITION_DEBT_FIELDS = [
    ["fixedBaseShares", "fixed_base_shares"],
    ["fixedQuoteShares", "fixed_quote_shares"],
    ["auctionDebtAsset", "auction_debt_asset"],
    ...POSITION_TERMS_FIELDS,
  ] as const;
  const POSITION_LIQUIDATION_FIELDS = [...POSITION_COLLATERAL_FIELDS, ...POSITION_DEBT_FIELDS.slice(0, 3)] as const;

  // Every listed field equals the position's post-instruction state. A closed
  // position's final state is empty: no collateral, shares, terms, or auction.
  function expectPositionPostState(
    event: any,
    position: PublicKey,
    fields: readonly (readonly [string, string])[]
  ): boolean {
    const account = svm.getAccount(position);
    const state =
      account === null
        ? Object.fromEntries(fields.map(([, field]) => [field, field === "auction_debt_asset" ? 255 : 0]))
        : (accountCoder.decode("BorrowPosition", Buffer.from(account.data)) as any);
    for (const [eventField, accountField] of fields) {
      expect(event[eventField].toString(), `position ${eventField}`).to.equal(state[accountField].toString());
    }
    return account === null;
  }

  function expectCollateralDeposited(transaction: Transaction, position: PublicKey) {
    const deposited = cpiEvent(transaction, "marketCollateralDeposited");
    expect(deposited.position.equals(position)).to.equal(true);
    expect(expectPositionPostState(deposited, position, [
      ...POSITION_COLLATERAL_FIELDS,
      ["positionId", "position_id"],
      ["owner", "owner"],
      ["auctionDebtAsset", "auction_debt_asset"],
    ])).to.equal(false);
    return deposited;
  }

  function expectCollateralWithdrawn(transaction: Transaction, position: PublicKey) {
    const withdrawn = cpiEvent(transaction, "marketCollateralWithdrawn");
    expect(withdrawn.position.equals(position)).to.equal(true);
    expect(withdrawn.closed).to.equal(expectPositionPostState(withdrawn, position, POSITION_COLLATERAL_FIELDS));
    return withdrawn;
  }

  function expectDebtUpdated(transaction: Transaction, position: PublicKey) {
    const updated = cpiEvent(transaction, "marketDebtUpdated");
    expect(updated.position.equals(position)).to.equal(true);
    expect(expectPositionPostState(updated, position, POSITION_DEBT_FIELDS)).to.equal(false);
    return updated;
  }

  function expectPositionLiquidated(transaction: Transaction, position: PublicKey) {
    const liquidated = cpiEvent(transaction, "borrowPositionLiquidated");
    expect(liquidated.borrowPosition.equals(position)).to.equal(true);
    expect(liquidated.closed).to.equal(expectPositionPostState(liquidated, position, POSITION_LIQUIDATION_FIELDS));
    return liquidated;
  }

  // Exactly one LP transfer receipt, published by the hook's self-CPI.
  function expectLpTransferred(
    transaction: Transaction,
    expected: {
      market: PublicKey;
      lpMint: PublicKey;
      tokenKind: number;
      sourceOwner: PublicKey;
      destinationOwner: PublicKey;
      amount: bigint;
    }
  ) {
    const transfer = cpiEvent(transaction, "lpTransferred");
    expect(transfer.market.equals(expected.market)).to.equal(true);
    expect(transfer.lpMint.equals(expected.lpMint)).to.equal(true);
    expect(transfer.tokenKind).to.equal(expected.tokenKind);
    expect(transfer.sourceOwner.equals(expected.sourceOwner)).to.equal(true);
    expect(transfer.destinationOwner.equals(expected.destinationOwner)).to.equal(true);
    expect(transfer.amount.toString()).to.equal(expected.amount.toString());
  }

  async function expectLeverageSwap(transaction: Transaction, lifecycle: string, origin: string) {
    const action = cpiEvent(transaction, lifecycle);
    const swap = cpiEvent(transaction, "swapExecuted");
    expect(swap.origin).to.deep.equal({ [origin]: {} });
    expect(swap.market.equals(action.market)).to.equal(true);
    expect(swap.trader.equals(action.owner)).to.equal(true);
    expect(swap.position.equals(action.position)).to.equal(true);
    for (const field of ["assetInSide", "feeAssetSide", "amountIn", "amountOut", "grossAmountOut",
      "amountInAfterFee", "baseFee", "divergenceFee", "volatilityFee", "retainedFee", "compoundedFee",
      "baseLiveReserve", "quoteLiveReserve"]) {
      expect(swap[field].toString(), `canonical swap ${field}`).to.equal(action.swap[field].toString());
    }
    await expectSwapMarketState(swap, swap.market);
    return swap;
  }

  // A swap's market state equals preview_market for the committed state in the
  // same slot; its supply, reserves, and growth indexes equal the account.
  async function expectSwapMarketState(swap: any, market: PublicKey) {
    const preview = decodePreviewMarketReturnData(
      await simulateReturnData(await new DuskWrite(createDuskProgram({provider: program.provider})).transaction("previewMarket", [], {accounts: {market}}))
    ) as any;
    const state = accountCoder.decode("Market", Buffer.from(svm.getAccount(market)!.data)) as any;
    expect(swap.market.equals(market)).to.equal(true);
    expect(BigInt(swap.startPriceE18.toString()) > 0n).to.equal(true);
    expect(swap.slot.toString()).to.equal(svm.getClock().slot.toString());
    expect(preview.slot.toString()).to.equal(swap.slot.toString());
    expect(swap.srlpSupply.toString()).to.equal(state.base_side.shares.srlp_supply.toString());
    expect(swap.srlpSupply.toString()).to.equal(state.quote_side.shares.srlp_supply.toString());
    expect(swap.baseLiveReserve.toString()).to.equal(state.base_side.reserves.live_reserve.toString());
    expect(swap.quoteLiveReserve.toString()).to.equal(state.quote_side.reserves.live_reserve.toString());
    for (const [name, side] of [["base", state.base_side], ["quote", state.quote_side]] as const) {
      const lending = preview[name];
      const publicDebt = BigInt(lending.fixedDebt.toString()) + BigInt(lending.isolatedDebt.toString());
      const cash = BigInt(side.reserves.cash_reserve.toString());
      const utilization = publicDebt === 0n ? 0n : publicDebt * 10_000n / (publicDebt + cash);
      expect(lending.utilizationBps.toString(), `${name} public utilization`).to.equal(utilization.toString());
      expect(BigInt(lending.totalDebt.toString())).to.equal(publicDebt + BigInt(lending.hlpFundingDebt.toString()));
      const snapshot = swap[name];
      expect(snapshot.spotPriceE18.toString(), `${name} spot price`).to.equal(
        preview[name].spotPriceE18.toString()
      );
      expect(snapshot.priceEmaE18.toString(), `${name} price EMA`).to.equal(
        preview[name].priceEmaE18.toString()
      );
      expect(snapshot.swapFeeGrowthIndexQ64.toString(), `${name} swap-fee growth`).to.equal(
        side.fees.swap_fee_growth_index_q64.toString()
      );
      expect(snapshot.interestGrowthIndexQ64.toString(), `${name} interest growth`).to.equal(
        side.fees.interest_growth_index_q64.toString()
      );
    }
    return state;
  }

  async function sendTransactionWithUncheckedSigners(
    transaction: Transaction,
    signers: Keypair[],
    uncheckedSigners: PublicKey[]
  ) {
    const { blockhash } = await connection.getLatestBlockhash();
    transaction.recentBlockhash = blockhash;
    transaction.feePayer = payer.publicKey;
    transaction.sign(...signers);
    for (const signer of uncheckedSigners) {
      transaction.addSignature(signer, Buffer.alloc(64));
    }

    svm.withSigverify(false);
    try {
      const result = svm.sendTransaction(transaction as any);
      if (result && typeof (result as any).err === "function") {
        const err = (result as any).err();
        if (err) {
          const meta = (result as any).meta?.();
          const prettyLogs = meta?.prettyLogs?.();
          throw new Error(`Transaction failed: ${err.toString?.() ?? err}\n${prettyLogs ?? ""}`);
        }
      }
      if (result && "err" in result && (result as any).err) {
        throw new Error(`Transaction failed: ${JSON.stringify((result as any).err)}`);
      }
      const computeUnits = (result as any)?.computeUnitsConsumed?.();
      if (computeUnits === undefined) {
        throw new Error("LiteSVM did not expose compute units for the submitted transaction");
      }
      recordTransactionComputeUnits(transaction, BigInt(computeUnits));
    } finally {
      svm.withSigverify(true);
    }
  }

  async function simulateReturnData(transaction: Transaction, expectedProgramId = DUSK_PROGRAM_ID): Promise<Buffer> {
    const { blockhash } = await connection.getLatestBlockhash();
    transaction.recentBlockhash = blockhash;
    transaction.feePayer = payer.publicKey;
    transaction.sign(payer);

    const result = svm.simulateTransaction(transaction as any) as any;
    if (result && typeof result.err === "function") {
      const err = result.err();
      const prettyLogs = result.meta?.()?.prettyLogs?.() ?? result.prettyLogs?.();
      throw new Error(`Simulation failed: ${err?.toString?.() ?? err}\n${prettyLogs ?? ""}`);
    }
    const meta = result?.meta?.();
    const computeUnits = meta?.computeUnitsConsumed?.();
    if (computeUnits === undefined) {
      throw new Error("LiteSVM did not expose compute units for the simulated transaction");
    }
    recordTransactionComputeUnits(transaction, BigInt(computeUnits));
    const returnData = meta?.returnData?.();
    if (!returnData) {
      throw new Error(`Simulation did not return data\n${meta?.prettyLogs?.() ?? ""}`);
    }
    const programId = new PublicKey(returnData.programId());
    expect(programId.toString()).to.equal(expectedProgramId.toString());
    return Buffer.from(returnData.data());
  }

  function upgradeableProgramData(authority: PublicKey) {
    const data = Buffer.alloc(45);
    data.writeUInt32LE(3, 0);
    data.writeBigUInt64LE(0n, 4);
    data[12] = 1;
    authority.toBuffer().copy(data, 13);
    return data;
  }

  async function createIsolatedProgram() {
    const isolatedSvm = createLiteSvm(new ComputeBudget());
    const programPath = DUSK_TEST_BINARY;
    isolatedSvm.addProgramFromFile(DUSK_PROGRAM_ID, programPath);
    isolatedSvm.addProgramFromFile(
      TOKEN_METADATA_PROGRAM_ID,
      path.join(__dirname, "../target/deploy/token_metadata_fixture.so")
    );
    const isolatedConnection = new LiteSVMConnection(isolatedSvm);
    const isolatedPayer = Keypair.generate();
    await isolatedConnection.requestAirdrop(isolatedPayer.publicKey, 10 * LAMPORTS_PER_SOL);
    const isolatedProvider = new AnchorProvider(
      isolatedConnection as any,
      new Wallet(isolatedPayer) as any,
      {}
    );
    const isolatedProgram = new Program({ ...idl, accounts: [] } as any, isolatedProvider as any);
    return {
      isolatedSvm,
      isolatedConnection,
      isolatedPayer,
      isolatedProgram,
    };
  }

  // The market address seed initialize_market requires from this payer.
  async function creationParamsHash(config = marketConfig(), oracle: OraclePolicyInput | null = null, bootstrapPriceE18: bigint | number = 0) {
    return Buffer.from(await marketParamsHash(program.coder, {
      creator: payer.publicKey,
      config,
      operatorInterestShareBps: 0,
      oracle,
      bootstrapPriceE18,
      launchFeeProgressOffset: 0,
    }));
  }

  // `paramsSeed` predates hash binding and only labels the call site; the
  // market address derives from the creator and configuration.
  async function initializeFinalMarket(paramsSeed: number, config = marketConfig(), oracle: OraclePolicyInput | null = null, expectedError?: string) {
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const quoteMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    return initializeFinalMarketWithMints(paramsSeed, baseMint, quoteMint, config, 6, {}, 6, oracle, expectedError);
  }

  async function initializeFinalMarketWithMints(
    paramsSeed: number,
    baseMint: PublicKey,
    quoteMint: PublicKey,
    config = marketConfig(),
    lpDecimals = 6,
    lpMints: Partial<{
      srlpMint: PublicKey;
      baseHlpMint: PublicKey;
      quoteHlpMint: PublicKey;
    }> = {},
    quoteLpDecimals = lpDecimals,
    oracle: OraclePolicyInput | null = null,
    expectedError?: string,
    bootstrapPriceE18: bigint | number = 0,
    paramsHashOverride?: Buffer
  ) {
    const paramsHash = paramsHashOverride ?? await creationParamsHash(config, oracle, bootstrapPriceE18);
    const [market] = deriveMarketAddress(baseMint, quoteMint, paramsHash);
    const srlpMint = lpMints.srlpMint ?? (await createHookedLpMint(market, lpDecimals, undefined, "srLP"));
    const baseHlpMint = lpMints.baseHlpMint ?? (await createHookedLpMint(market, lpDecimals));
    const quoteHlpMint = lpMints.quoteHlpMint ?? (await createHookedLpMint(market, quoteLpDecimals));
    const srlpTokenMetadata = deriveTokenMetadataAddress(srlpMint)[0];
    const baseHlpTokenMetadata = deriveTokenMetadataAddress(baseHlpMint)[0];
    const quoteHlpTokenMetadata = deriveTokenMetadataAddress(quoteHlpMint)[0];
    const baseHlpSrlpVault = deriveHlpSrlpVaultAddress(market, baseHlpMint, srlpMint)[0];
    const quoteHlpSrlpVault = deriveHlpSrlpVaultAddress(market, quoteHlpMint, srlpMint)[0];
    const baseReserveVault = deriveMarketReserveVaultAddress(market, baseMint)[0];
    const quoteReserveVault = deriveMarketReserveVaultAddress(market, quoteMint)[0];
    const baseCollateralVault = deriveMarketCollateralVaultAddress(market, baseMint)[0];
    const quoteCollateralVault = deriveMarketCollateralVaultAddress(market, quoteMint)[0];

    const tx = await program.methods
      .initializeMarket({
        config,
        oracle,
        paramsHash: [...paramsHash],
        bootstrapPriceE18: new anchor.BN(bootstrapPriceE18.toString()),
        launchFeeProgressOffset: 0,
        operatorInterestShareBps: 0,
        srlpMetadata: { name: "Omnipair V2 (Dusk) srLP", symbol: "srLP", uri: "https://omnipair.fi/metadata/dusk/srlp.json" },
        baseHlpMetadata: { name: "Omnipair V2 (Dusk) Base hLP", symbol: "hLP", uri: "https://omnipair.fi/metadata/dusk/base-hlp.json" },
        quoteHlpMetadata: { name: "Omnipair V2 (Dusk) Quote hLP", symbol: "hLP", uri: "https://omnipair.fi/metadata/dusk/quote-hlp.json" },
      })
      .accounts({
        payer: payer.publicKey,
        baseMint,
        quoteMint,
        market,
        futarchyAuthority,
        srlpMint,
        baseHlpMint,
        quoteHlpMint,
        srlpTokenMetadata,
        baseHlpTokenMetadata,
        quoteHlpTokenMetadata,
        baseReserveVault,
        quoteReserveVault,
        baseCollateralVault,
        quoteCollateralVault,
        teamTreasury,
        teamTreasuryWsolAccount,
        systemProgram: SystemProgram.programId,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        sysvarInstructions: SYSVAR_INSTRUCTIONS_PUBKEY,
        tokenMetadataProgram: TOKEN_METADATA_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .instruction();
    // LiteSVM's slot warp does not advance SlotHashes automatically. Model the
    // latest bank entry before invoking the real lookup table program.
    const latestSlotHash = svm.getSlotHashes()[0];
    latestSlotHash.slot = svm.getClock().slot;
    latestSlotHash.hash = (await connection.getLatestBlockhash()).blockhash;
    svm.setSlotHashes([latestSlotHash]);
    const lookupPlan = marketCreationLookupTablePlan({
      payer: payer.publicKey,
      recentSlot: Number(latestSlotHash.slot),
      initializeMarketInstruction: tx,
    });
    await connection.sendTransaction(new Transaction().add(lookupPlan.createInstruction), [payer]);
    for (const extendInstruction of lookupPlan.extendInstructions) {
      await connection.sendTransaction(new Transaction().add(extendInstruction), [payer]);
    }
    svm.warpToSlot(svm.getClock().slot + 1n);
    svm.expireBlockhash();
    const lookupData = svm.getAccount(lookupPlan.address)?.data;
    if (!lookupData) throw new Error("Market creation lookup table was not created");
    const lookupTable = new AddressLookupTableAccount({
      key: lookupPlan.address,
      state: AddressLookupTableAccount.deserialize(lookupData),
    });
    const versionedTx = marketCreationV0Transaction({
      payer: payer.publicKey,
      recentBlockhash: (await connection.getLatestBlockhash()).blockhash,
      initializeMarketInstruction: tx,
      lookupTable,
    });
    versionedTx.sign([payer]);
    expect(versionedTx.serialize().length).to.be.at.most(1_232);
    if (expectedError) {
      const treasuryBefore=Buffer.from(svm.getAccount(teamTreasuryWsolAccount)!.data);
      let error: unknown;
      try {await connection.sendTransaction(versionedTx);} catch(e) {error=e;}
      expect(String(error)).to.include(expectedError);
      for (const key of [market,baseReserveVault,quoteReserveVault,baseCollateralVault,quoteCollateralVault,
        srlpTokenMetadata,baseHlpTokenMetadata,quoteHlpTokenMetadata]) expect(svm.getAccount(key)).to.equal(null);
      expect(Buffer.from(svm.getAccount(teamTreasuryWsolAccount)!.data).equals(treasuryBefore)).to.equal(true);
    } else {
      await connection.sendTransaction(versionedTx);
      expect(svm.getAccount(srlpTokenMetadata)).to.not.equal(null);
      expect(svm.getAccount(baseHlpTokenMetadata)).to.not.equal(null);
      expect(svm.getAccount(quoteHlpTokenMetadata)).to.not.equal(null);
      const event=cpiEvent(versionedTx,"marketCreated");
      expect(event.oracle.lambdaBps).to.equal(oracle?.lambdaBps ?? 0);
      expect(event.oracle.provider.equals(oracle ? new PublicKey(oracle.provider) : PublicKey.default)).to.equal(true);
    }
    return {
      baseMint,
      quoteMint,
      paramsHash,
      market,
      srlpMint,
      baseHlpMint,
      quoteHlpMint,
      srlpTokenMetadata,
      baseHlpTokenMetadata,
      quoteHlpTokenMetadata,
      baseHlpSrlpVault,
      quoteHlpSrlpVault,
      baseReserveVault,
      quoteReserveVault,
      baseCollateralVault,
      quoteCollateralVault,
    };
  }

  async function createOwnerAssetAccounts(
    fixture: Awaited<ReturnType<typeof initializeFinalMarket>>,
    baseMintAmount: number | bigint = 1_000_000,
    quoteMintAmount: number | bigint = 2_000_000
  ) {
    const baseTokenProgram = (await connection.getAccountInfo(fixture.baseMint))!.owner;
    const quoteTokenProgram = (await connection.getAccountInfo(fixture.quoteMint))!.owner;
    const ownerBaseAccount = await createAccount(
      connection as any,
      payer,
      fixture.baseMint,
      payer.publicKey,
      undefined,
      undefined,
      baseTokenProgram
    );
    const ownerQuoteAccount = await createAccount(
      connection as any,
      payer,
      fixture.quoteMint,
      payer.publicKey,
      undefined,
      undefined,
      quoteTokenProgram
    );
    const ownerSrlpAccount = await createToken2022Ata(fixture.srlpMint, payer.publicKey);
    await mintTo(connection as any, payer, fixture.baseMint, ownerBaseAccount, payer, baseMintAmount, [], undefined, baseTokenProgram);
    await mintTo(connection as any, payer, fixture.quoteMint, ownerQuoteAccount, payer, quoteMintAmount, [], undefined, quoteTokenProgram);
    return {
      ownerBaseAccount,
      ownerQuoteAccount,
      ownerSrlpAccount,
    };
  }

  async function createRecipientAssetAccounts(
    fixture: Awaited<ReturnType<typeof initializeFinalMarket>>,
    owner: PublicKey
  ) {
    const baseAccount = await createAccount(connection as any, payer, fixture.baseMint, owner);
    const quoteAccount = await createAccount(connection as any, payer, fixture.quoteMint, owner);
    return { baseAccount, quoteAccount };
  }

  async function createToken2022Ata(mint: PublicKey, owner: PublicKey) {
    const ata = getAssociatedTokenAddressSync(mint, owner, true, TOKEN_2022_PROGRAM_ID);
    await connection.sendTransaction(
      new Transaction().add(
        createAssociatedTokenAccountIdempotentInstruction(
          payer.publicKey,
          ata,
          owner,
          mint,
          TOKEN_2022_PROGRAM_ID
        )
      ),
      [payer]
    );
    return ata;
  }

  // Legacy-SPL asset mints at fixed addresses, for a market whose leverage
  // instructions a compute scenario measures (see `fixedKeypair`).
  async function fixedAssetMints(label: string, decimals: { base: number; quote: number }) {
    const mint = (side: "base" | "quote") => createMint(
      connection as any, payer, payer.publicKey, null, decimals[side], fixedKeypair(`${label}:${side}_mint`)
    );
    return { base: await mint("base"), quote: await mint("quote") };
  }

  async function addBalancedLiquidity(
    paramsSeed: number,
    config = marketConfig(),
    amounts: {
      baseDeposit: number | bigint;
      quoteDeposit: number | bigint;
      minSrlp: number | bigint;
      baseMint: number | bigint;
      quoteMint: number | bigint;
    } = {
      baseDeposit: 100_000,
      quoteDeposit: 200_000,
      minSrlp: 100_000,
      baseMint: 1_000_000,
      quoteMint: 2_000_000,
    },
    mintDecimals: number | { base: number; quote: number } = 6,
    assetTokenProgram = TOKEN_PROGRAM_ID,
    assetMints?: { base: PublicKey; quote: PublicKey },
    beforeSeed?: (fixture: Awaited<ReturnType<typeof initializeFinalMarket>>) => Promise<{pubkey: PublicKey; isWritable: boolean; isSigner: boolean}[]>,
    oracle: OraclePolicyInput | null = null
  ) {
    const baseDecimals = typeof mintDecimals === "number" ? mintDecimals : mintDecimals.base;
    const quoteDecimals = typeof mintDecimals === "number" ? mintDecimals : mintDecimals.quote;
    const fixture = assetMints
      ? await initializeFinalMarketWithMints(paramsSeed, assetMints.base, assetMints.quote, config, baseDecimals, {}, quoteDecimals, oracle)
      : baseDecimals === 6 && quoteDecimals === 6 && assetTokenProgram.equals(TOKEN_PROGRAM_ID)
      ? await initializeFinalMarket(paramsSeed, config, oracle)
      : await initializeFinalMarketWithMints(
          paramsSeed,
          await createMint(connection as any, payer, payer.publicKey, null, baseDecimals, undefined, undefined, assetTokenProgram),
          await createMint(connection as any, payer, payer.publicKey, null, quoteDecimals, undefined, undefined, assetTokenProgram),
          config,
          baseDecimals,
          {},
          quoteDecimals,
          oracle
        );
    const oracleAccounts = beforeSeed ? await beforeSeed(fixture) : [];
    const ownerAccounts = await createOwnerAssetAccounts(fixture, amounts.baseMint, amounts.quoteMint);

    const tx = await program.methods
      .addLiquidity({
        baseDepositAmount: new BN(amounts.baseDeposit.toString()),
        quoteDepositAmount: new BN(amounts.quoteDeposit.toString()),
        minSrlpAmount: new BN(amounts.minSrlp.toString()),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerBaseAccount: ownerAccounts.ownerBaseAccount,
        ownerQuoteAccount: ownerAccounts.ownerQuoteAccount,
        ownerSrlpAccount: ownerAccounts.ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.baseMint,
          "srlp"
        )[0],
        quoteYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.quoteMint,
          "srlp"
        )[0],
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .remainingAccounts(oracleAccounts)
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    standOutflowBalances(fixture.market);

    return {
      ...fixture,
      ...ownerAccounts,
    };
  }

  // Accounting fixtures sometimes exit an entire pool in a single call.
  // Simulate a mature, replenished floor from earlier larger balances.
  // At the inherited 10% burst this gives the same room as the historical
  // 100% test fixture. No operator or emergency setting can enable a 100%
  // burst. Breaker and policy tests use the observed balances themselves.
  function standOutflowBalances(marketAddress: PublicKey, historicalMultiple = 10n) {
    editOutflow(marketAddress, (outflow) => {
      for (const side of outflow.sides) {
        const [reserve, collateral, leverage] = side.observed.map((value: { toString(): string }) => BigInt(value.toString()));
        const cash = reserve + leverage;
        for (const [meter, balance] of [cash, cash + collateral].entries()) {
          side.meters[meter].level_nad = new BN(0);
          if (balance === 0n) continue;
          const prior = balance * historicalMultiple <= (1n << 64n) - 1n ? balance * historicalMultiple : balance;
          side.meters[meter].floor_nad = new BN((prior * 1_000_000_000n).toString());
          side.meters[meter].floor_init_slot = new BN(1);
        }
      }
    });
  }

  // Leaves `room` atoms of payout room on one side (0 base, 1 quote), as if
  // the day's other outflows had used the rest of the 75% lane claims
  // and repaid leverage withdrawals share with borrows, on both meters.
  function squeezeOutflowRoom(marketAddress: PublicKey, side: number, room: bigint) {
    standOutflowBalances(marketAddress);
    editOutflow(marketAddress, (outflow) => {
      const share = 1_000n; // The fixture inherits the market default.
      for (const meter of outflow.sides[side].meters) {
        const lane = BigInt(meter.floor_nad.toString()) * share / 10_000n * 3n / 4n;
        meter.level_nad = new BN((lane - room * 1_000_000_000n).toString());
      }
    });
  }

  function editOutflow(marketAddress: PublicKey, edit: (outflow: any) => void) {
    const account = svm.getAccount(marketAddress);
    expect(account).to.not.equal(null);
    const market = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    edit(market.outflow);
    // Market exceeds Anchor's generic encoder buffer; use its generated layout.
    const body = Buffer.alloc(account!.data.length - 8);
    const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
    const data = Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"),
      body.subarray(0, length),
    ]);
    expect(data.length).to.equal(account!.data.length);
    svm.setAccount(marketAddress, { ...account!, data: new Uint8Array(data) });
  }

  // `fixedLabel` fixes the policy keys, which the market address depends on.
  function normalizedTestOracle(lambda = 2500, fixedLabel?: string) {
    const policyKey = (role: string) => (fixedLabel ? fixedKeypair(`${fixedLabel}:${role}`) : Keypair.generate()).publicKey;
    const key=policyKey("oracle_account"), owner=policyKey("oracle_provider");
    const policy={format:1,provider:owner,baseAccount:key,quoteAccount:PublicKey.default,
      baseFeedId:Array(32).fill(7),quoteFeedId:Array(32).fill(0),lambdaBps:lambda,
      adjustmentCapNad:new BN(2_000_000_000),maxAgeSeconds:60,maxAgeSlots:new BN(100),
      maxConfidenceBps:100,maxPublishSkewSeconds:0};
    const metas=lambda===0?[]:[{pubkey:key,isSigner:false,isWritable:false}];
    const publish=(fixture: Awaited<ReturnType<typeof initializeFinalMarket>>, sequence = 1n) => {
      const now=svm.getClock();
      if (now.unixTimestamp<=0n) {now.unixTimestamp=1000n;svm.setClock(now);}
      const data=Buffer.alloc(145);data.set(Buffer.from("DOPRV001"));data.fill(7,8,40);
      data.set(fixture.baseMint.toBytes(),40);data.set(fixture.quoteMint.toBytes(),72);
      data.writeBigUInt64LE(3_000_000_000n,104);data.writeBigInt64LE(now.unixTimestamp,120);
      data.writeBigUInt64LE(now.slot,128);data.writeBigUInt64LE(sequence,136);data[144]=1;
      svm.setAccount(key,{lamports:10_000_000,data,owner,executable:false});
      return metas;
    };
    return {key,owner,policy,metas,publish};
  }

  async function openBaseHedge(
    fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>,
    depositAmount: number | bigint = 10_000,
    existingOwnerBaseHlpAccount?: PublicKey,
    oracleAccounts: {pubkey: PublicKey; isWritable: boolean; isSigner: boolean}[] = []
  ) {
    const ownerBaseHlpAccount =
      existingOwnerBaseHlpAccount ??
      (await createToken2022Ata(fixture.baseHlpMint, payer.publicKey));
    const hlpSrlpAccount = deriveHlpSrlpVaultAddress(
      fixture.market,
      fixture.baseHlpMint,
      fixture.srlpMint
    )[0];
    const baseYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.baseHlpMint,
      fixture.baseMint,
      "hlp"
    )[0];
    const quoteYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.baseHlpMint,
      fixture.quoteMint,
      "hlp"
    )[0];
    await initializeYieldAccounts(fixture, payer.publicKey, fixture.baseHlpMint, "hlp");

    const tx = await program.methods
      .depositSingleSided({
        depositAmount: new BN(depositAmount.toString()),
        minHlpAmount: new BN(1),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.baseHlpMint,
        oppositeHlpMint: fixture.quoteHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount,
        ownerHlpAccount: ownerBaseHlpAccount,
        hlpSrlpAccount,
        baseYieldAccount,
        quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .remainingAccounts([...hlpSwapAccounts(fixture), ...oracleAccounts])
      .transaction();
    await connection.sendTransaction(tx, [payer]);

    return {
      ownerBaseHlpAccount,
      hlpSrlpAccount,
      baseYieldAccount,
      quoteYieldAccount,
    };
  }

  async function openQuoteHedge(
    fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>,
    depositAmount: number | bigint = 20_000,
    existingOwnerQuoteHlpAccount?: PublicKey,
    oracleAccounts: {pubkey: PublicKey; isWritable: boolean; isSigner: boolean}[] = []
  ) {
    const ownerQuoteHlpAccount =
      existingOwnerQuoteHlpAccount ??
      (await createToken2022Ata(fixture.quoteHlpMint, payer.publicKey));
    const hlpSrlpAccount = deriveHlpSrlpVaultAddress(
      fixture.market,
      fixture.quoteHlpMint,
      fixture.srlpMint
    )[0];
    const baseYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.quoteHlpMint,
      fixture.baseMint,
      "hlp"
    )[0];
    const quoteYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.quoteHlpMint,
      fixture.quoteMint,
      "hlp"
    )[0];
    await initializeYieldAccounts(fixture, payer.publicKey, fixture.quoteHlpMint, "hlp");

    const tx = await program.methods
      .depositSingleSided({
        depositAmount: new BN(depositAmount.toString()),
        minHlpAmount: new BN(1),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.quoteHlpMint,
        oppositeHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerQuoteAccount,
        ownerHlpAccount: ownerQuoteHlpAccount,
        hlpSrlpAccount,
        baseYieldAccount,
        quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .remainingAccounts([...hlpSwapAccounts(fixture), ...oracleAccounts])
      .transaction();
    await connection.sendTransaction(tx, [payer]);

    return {
      ownerQuoteHlpAccount,
      hlpSrlpAccount,
      baseYieldAccount,
      quoteYieldAccount,
    };
  }

  async function burnHlpDirectly(lpMint: PublicKey, ownerLpAccount: PublicKey, amount: bigint) {
    const burnIx = createBurnCheckedInstruction(
      ownerLpAccount,
      lpMint,
      payer.publicKey,
      amount,
      6,
      [],
      TOKEN_2022_PROGRAM_ID
    );
    await connection.sendTransaction(new Transaction().add(burnIx), [payer]);
  }

  /** The program's hLP settlement prefix: srLP mint and both vaults' srLP
   * accounts. Everything after it is hook or callback accounts. */
  function hlpSwapAccounts(fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>) {
    return [
      {
        pubkey: fixture.srlpMint,
        isWritable: true,
        isSigner: false,
      },
      {
        pubkey: fixture.baseHlpSrlpVault,
        isWritable: true,
        isSigner: false,
      },
      {
        pubkey: fixture.quoteHlpSrlpVault,
        isWritable: true,
        isSigner: false,
      },
    ];
  }

  async function swapBaseForQuote(
    fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>,
    remainingAccounts: { pubkey: PublicKey; isWritable: boolean; isSigner: boolean }[] = [],
    exactAssetIn: number | bigint = 1_000,
    minAssetOut: number | bigint = 1_900
  ) {
    let builder = program.methods
      .swap({
        exactAssetIn: new BN(exactAssetIn.toString()),
        minAssetOut: new BN(minAssetOut.toString()),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        trader: payer.publicKey,
        assetInMint: fixture.baseMint,
        assetOutMint: fixture.quoteMint,
        reserveInVault: fixture.baseReserveVault,
        reserveOutVault: fixture.quoteReserveVault,
        traderAssetInAccount: fixture.ownerBaseAccount,
        traderAssetOutAccount: fixture.ownerQuoteAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      });
    if (remainingAccounts.length > 0) {
      builder = builder.remainingAccounts(remainingAccounts);
    }
    const tx = await builder.transaction();
    return connection.sendTransactionMeasured(tx, [payer]);
  }

  async function swapQuoteForBase(
    fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>,
    remainingAccounts: { pubkey: PublicKey; isWritable: boolean; isSigner: boolean }[] = [],
    exactAssetIn = 2_000,
    minAssetOut = 900
  ) {
    let builder = program.methods
      .swap({
        exactAssetIn: new BN(exactAssetIn),
        minAssetOut: new BN(minAssetOut),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        trader: payer.publicKey,
        assetInMint: fixture.quoteMint,
        assetOutMint: fixture.baseMint,
        reserveInVault: fixture.quoteReserveVault,
        reserveOutVault: fixture.baseReserveVault,
        traderAssetInAccount: fixture.ownerQuoteAccount,
        traderAssetOutAccount: fixture.ownerBaseAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      });
    if (remainingAccounts.length > 0) {
      builder = builder.remainingAccounts(remainingAccounts);
    }
    const tx = await builder.transaction();
    return connection.sendTransactionMeasured(tx, [payer]);
  }

  // Dynamic surcharge is retained only while a center move is pending. Let the
  // AMM price EMA catch up with the last trade and open a new slot, so the
  // next operation values a center move toward that off-center price.
  function letPriceEmaFollowLastTrade(
    fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>,
    settledRisk = false
  ) {
    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const market = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(market.amm.last_trade_price_e18.eq(market.amm.center_price_e18)).to.equal(false);
    market.amm.price_ema_e18 = market.amm.last_trade_price_e18;
    if (settledRisk) {
      // A synthetic settled risk snapshot, independent of the residual under test.
      const spot = market.last_marginal_observation_e18;
      market.risk.base_price_ema_e18 = spot;
      market.risk.quote_price_ema_e18 = new BN(10).pow(new BN(36)).div(spot);
    }
    // Market exceeds Anchor's generic encoder buffer; use its generated layout.
    const body = Buffer.alloc(account!.data.length - 8);
    const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
    const data = Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"),
      body.subarray(0, length),
    ]);
    expect(data.length).to.equal(account!.data.length);
    svm.setAccount(fixture.market, { ...account!, data: new Uint8Array(data) });
    svm.warpToSlot(svm.getClock().slot + 1n);
    svm.expireBlockhash();
  }

  function currentConcentrationDeltaNad(
    fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>
  ) {
    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const market = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    const base = BigInt(market.base_side.reserves.live_reserve.toString());
    const quoteAtCenter =
      (BigInt(market.quote_side.reserves.live_reserve.toString()) * PRICE_SCALE) /
      BigInt(market.amm.center_price_e18.toString());
    const sum = base + quoteAtCenter;
    const denominator = sum * sum;
    const qNumerator = 4n * base * quoteAtCenter;
    return ((denominator - qNumerator) * 1_000_000_000n) / denominator;
  }

  async function orderFeeRecipient(mint: PublicKey, tokenProgram = TOKEN_PROGRAM_ID) {
    const authority = accountCoder.decode("FutarchyAuthority", Buffer.from(svm.getAccount(futarchyAuthority)!.data)) as any;
    const treasury = authority.recipients.futarchy_treasury;
    const ata = getAssociatedTokenAddressSync(mint, treasury, true, tokenProgram);
    await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(
      payer.publicKey, ata, treasury, mint, tokenProgram)), [payer]);
    return ata;
  }

  async function openQuoteDebtLeverage(
    fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>,
    marginAmount = 1_000,
    remainingAccounts: { pubkey: PublicKey; isWritable: boolean; isSigner: boolean }[] = [],
    multiplierBps = 20_000,
    debtAsset = 1,
    oracleBudget = false,
    referral?: { partner: PublicKey; accrual: PublicKey },
    positionId = Keypair.generate().publicKey,
    minCollateralOut = 1,
    previewOpen?: (event: any) => void,
  ) {
    const leveragePosition = deriveLeveragePositionAddress(fixture.market, payer.publicKey, positionId)[0];
    const leverageCollateralVault = deriveLeverageCollateralVaultAddress(
      fixture.market,
      (debtAsset === 1 ? fixture.baseMint : fixture.quoteMint)
    )[0];

    let builder = program.methods
      .openLeverage({
        positionId,
        debtAsset,
        marginAmount: new BN(marginAmount),
        multiplierBps: new BN(multiplierBps),
        minCollateralOut: new BN(minCollateralOut),
        referrer: referral ? payer.publicKey : null,
        positionOwner: null,
        limitPriceE18: new BN(0),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        payer: payer.publicKey,
        leveragePosition,
        debtMint: debtAsset === 1 ? fixture.quoteMint : fixture.baseMint,
        collateralMint: debtAsset === 1 ? fixture.baseMint : fixture.quoteMint,
        debtReserveVault: debtAsset === 1 ? fixture.quoteReserveVault : fixture.baseReserveVault,
        collateralReserveVault: debtAsset === 1 ? fixture.baseReserveVault : fixture.quoteReserveVault,
        leverageCollateralVault,
        ownerDebtAccount: debtAsset === 1 ? fixture.ownerQuoteAccount : fixture.ownerBaseAccount,
        referralPartner: referral?.partner ?? null,
        referralAccrual: referral?.accrual ?? null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      });
    if (remainingAccounts.length > 0) {
      builder = builder.remainingAccounts(remainingAccounts);
    }
    const tx = await builder.transaction();
    if (oracleBudget) tx.instructions.unshift(ComputeBudgetProgram.requestHeapFrame({bytes:256*1024}),
      ComputeBudgetProgram.setComputeUnitLimit({units:1_400_000}));
    if (previewOpen) {
      const simulation = new Transaction({feePayer: payer.publicKey, recentBlockhash: svm.latestBlockhash()});
      simulation.add(ComputeBudgetProgram.setComputeUnitLimit({ units: Number(LITESVM_COMPUTE_UNIT_LIMIT) }), ...tx.instructions);
      simulation.sign(payer);
      const result = svm.simulateTransaction(simulation);
      if (result instanceof FailedTransactionMetadata) throw new Error(result.meta().prettyLogs());
      const opened = cpiEvents(simulation, result.meta()).filter(event => event.name === "leveragePositionOpened");
      expect(opened).to.have.length(1);
      previewOpen(opened[0].data);
    }
    const measurement = await connection.sendTransactionMeasured(tx, [payer]);

    return {
      positionId,
      leveragePosition,
      leverageCollateralVault,
      measurement,
    };
  }

  async function configureReferralPartner(
    referrer: PublicKey,
    interestShareBps = 7_500,
    active = true
  ) {
    const referralPartner = deriveReferralPartnerAddress(referrer)[0];
    const tx = await program.methods
      .configureReferralPartner({ referrer, interestShareBps, active })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        referralPartner,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    return referralPartner;
  }

  async function initializeReferralAccrual(
    referrer: PublicKey,
    market: PublicKey,
    assetMint: PublicKey
  ) {
    const referralPartner = deriveReferralPartnerAddress(referrer)[0];
    const referralAccrual = deriveReferralAccrualAddress(
      referralPartner,
      market,
      assetMint
    )[0];
    const tx = await program.methods
      .initializeReferralAccrual()
      .accounts({
        payer: payer.publicKey,
        referralPartner,
        market,
        assetMint,
        referralAccrual,
        systemProgram: SystemProgram.programId,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    return referralAccrual;
  }

  async function updateInterestRevenue(
    interestBps: number | null,
    maxReferralInterestShareBps: number | null = null
  ) {
    const tx = await program.methods
      .updateProtocolRevenue({
        swapBps: null,
        interestBps,
        maxReferralInterestShareBps,
        protocolAuctionSplit: null,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
  }

  function advanceClockByYear() {
    const clock = svm.getClock();
    clock.slot += 78_840_000n;
    clock.unixTimestamp += 31_536_000n;
    svm.setClock(clock);
    svm.expireBlockhash();
  }

  it("initializes a final srLP/hLP market with hooked Token-2022 LP mints", async function () {
    const fixture = await initializeFinalMarket(42);
    trackV2Instruction("initializeMarket", this.test?.title);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.asset_mint.toString()).to.equal(fixture.baseMint.toString());
    expect(decoded.quote_side.asset_mint.toString()).to.equal(fixture.quoteMint.toString());
    expect(decoded.srlp_mint.toString()).to.equal(fixture.srlpMint.toString());
    expect(decoded.base_side.hlp_mint.toString()).to.equal(fixture.baseHlpMint.toString());
    expect(decoded.quote_side.hlp_mint.toString()).to.equal(fixture.quoteHlpMint.toString());
    expect(decoded.base_hlp_vault.srlp_vault.toString()).to.equal(
      fixture.baseHlpSrlpVault.toString()
    );
    expect(decoded.quote_hlp_vault.srlp_vault.toString()).to.equal(
      fixture.quoteHlpSrlpVault.toString()
    );
    expect(svm.getAccount(fixture.srlpTokenMetadata)).to.not.equal(null);
    expect(svm.getAccount(fixture.baseHlpTokenMetadata)).to.not.equal(null);
    expect(svm.getAccount(fixture.quoteHlpTokenMetadata)).to.not.equal(null);
  });

  it("corrects LP metadata only for the operator and preserves mint/market accounting", async function () {
    const f = await initializeFinalMarket(243);
    const write = new DuskWrite(program);
    const outsider = Keypair.generate();
    await connection.requestAirdrop(outsider.publicKey, LAMPORTS_PER_SOL);
    const metadata = { name: "USDC hLP", symbol: "hUSDC", uri: "https://example.invalid/usdc-hlp.json" };
    const params = { market: f.market, operator: payer.publicKey, lpMint: f.quoteHlpMint, metadata };
    const marketBefore = Buffer.from(svm.getAccount(f.market)!.data);
    const mintBefore = Buffer.from(svm.getAccount(f.quoteHlpMint)!.data);
    const metadataBefore = Buffer.from(svm.getAccount(f.quoteHlpTokenMetadata)!.data);
    const original = Metadata.deserialize(metadataBefore)[0];
    for (const [label, overrides] of [
      ["unrelated signer", { operator: outsider.publicKey }],
      ["asset mint instead of LP", { lpMint: f.baseMint }],
    ] as const) {
      const ix = await write.updateLpMetadataInstruction({ ...params, ...overrides });
      let error: unknown;
      try { await connection.sendTransaction(new Transaction().add(ix), [payer, ...(label === "unrelated signer" ? [outsider] : [])]); } catch (caught) { error = caught; }
      expect(error, label).to.not.equal(undefined);
      expect(Buffer.from(svm.getAccount(f.quoteHlpTokenMetadata)!.data).equals(metadataBefore)).to.equal(true);
    }
    const wrongMetadata = await program.methods.updateLpMetadata(metadata).accounts({
      ...params, tokenMetadata: f.baseHlpTokenMetadata, tokenMetadataProgram: TOKEN_METADATA_PROGRAM_ID,
    }).instruction();
    let error: unknown;
    try { await connection.sendTransaction(new Transaction().add(wrongMetadata), [payer]); } catch (caught) { error = caught; }
    expect(error, "metadata PDA for another LP").to.not.equal(undefined);
    const invalid = await program.methods.updateLpMetadata({ ...metadata, name: "x".repeat(33) }).accounts({
      ...params, tokenMetadata: f.quoteHlpTokenMetadata, tokenMetadataProgram: TOKEN_METADATA_PROGRAM_ID,
    }).instruction();
    error = undefined;
    try { await connection.sendTransaction(new Transaction().add(invalid), [payer]); } catch (caught) { error = caught; }
    expect(error, "on-chain metadata bounds").to.not.equal(undefined);
    const ix = await write.updateLpMetadataInstruction(params);
    expect(ix.keys.filter(key => key.isWritable).map(key => key.pubkey.toBase58())).to.deep.equal([f.quoteHlpTokenMetadata.toBase58()]);
    await connection.sendTransaction(new Transaction().add(ix), [payer]);
    trackV2Instruction("updateLpMetadata", this.test?.title);
    const corrected = Metadata.deserialize(Buffer.from(svm.getAccount(f.quoteHlpTokenMetadata)!.data))[0];
    expect(corrected.data.name.replace(/\0+$/g, "")).to.equal(metadata.name);
    expect(corrected.data.symbol.replace(/\0+$/g, "")).to.equal(metadata.symbol);
    expect(corrected.data.uri.replace(/\0+$/g, "")).to.equal(metadata.uri);
    expect(corrected.updateAuthority.toBase58()).to.equal(original.updateAuthority.toBase58());
    expect(corrected.isMutable).to.equal(original.isMutable);
    expect({ ...corrected.data, ...metadata }).to.deep.equal({ ...original.data, ...metadata });
    expect(Buffer.from(svm.getAccount(f.market)!.data).equals(marketBefore)).to.equal(true);
    expect(Buffer.from(svm.getAccount(f.quoteHlpMint)!.data).equals(mintBefore)).to.equal(true);
    // The same instruction is usable for all current LP receipt kinds.
    const junior = await new DuskTranches(createDuskProgram({ connection: connection as any })).initialize({ market: f.market, payer: payer.publicKey });
    await connection.sendTransaction(junior.transaction, [payer]);
    for (const lpMint of [f.srlpMint, f.baseHlpMint, junior.juniorMint]) {
      await connection.sendTransaction(new Transaction().add(await write.updateLpMetadataInstruction({ ...params, lpMint })), [payer]);
    }
  });

  it("creates normalized and Pyth oracle markets atomically without a live report", async function () {
    const normalized=normalizedTestOracle().policy;
    const pyth={...normalized,format:2,provider:new PublicKey("rec5EKMGg6MxZYaMdyBfgwp4d5rB9T1VQH5pJv5LtFJ"),
      quoteAccount:Keypair.generate().publicKey,quoteFeedId:Array(32).fill(8),maxPublishSkewSeconds:5};
    for (const oracle of [normalized,pyth]) {
      const fixture=await initializeFinalMarket(202,marketConfig(),oracle);
      const state=accountCoder.decode("Market",Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
      expect(state.oracle.policy.lambda_bps).to.equal(oracle.lambdaBps);
      expect(state.oracle.policy.base_account.equals(oracle.baseAccount)).to.equal(true);
      expect(state.oracle.last_observation.price_e18.toString()).to.equal("0");
      expect(state.base_side.shares.srlp_supply.toString()).to.equal("0");
    }
  });

  it("funds all four provider/layout combinations and rejects a missing or stale leg atomically", async function () {
    const receiver=new PublicKey("rec5EKMGg6MxZYaMdyBfgwp4d5rB9T1VQH5pJv5LtFJ");
    for (const format of [1,2,3,4]) {
      const source=normalizedTestOracle();
      const ratio=[2,4].includes(format), pyth=[2,3].includes(format);
      const secondary=Keypair.generate().publicKey;
      const policy={...source.policy,format,provider:pyth?receiver:source.owner,
        quoteAccount:ratio?secondary:PublicKey.default,quoteFeedId:Array(32).fill(ratio?8:0),maxPublishSkewSeconds:ratio?5:0};
      const f=await initializeFinalMarket(207+format,marketConfig(),policy);
      const accounts=await createOwnerAssetAccounts(f);
      let clock=svm.getClock();if(clock.unixTimestamp<=0n){clock.unixTimestamp=1000n;svm.setClock(clock);}
      const denomination=Keypair.generate().publicKey;
      const publish=(key:PublicKey,id:number,price:bigint,asset:PublicKey) => {
        clock=svm.getClock();
        const data=Buffer.alloc(pyth?134:145);
        if(pyth){
          data.set(createHash("sha256").update("account:PriceUpdateV2").digest().subarray(0,8));
          data[40]=1;data.fill(id,41,73);data.writeBigInt64LE(price,73);data.writeInt32LE(-9,89);
          data.writeBigInt64LE(clock.unixTimestamp,93);data.writeBigUInt64LE(clock.slot,125);
        }else{
          data.set(Buffer.from("DOPRV001"));data.fill(id,8,40);data.set(asset.toBytes(),40);
          data.set((ratio?denomination:f.quoteMint).toBytes(),72);data.writeBigUInt64LE(price,104);
          data.writeBigInt64LE(clock.unixTimestamp,120);data.writeBigUInt64LE(clock.slot,128);
          data.writeBigUInt64LE(1n,136);data[144]=1;
        }
        svm.setAccount(key,{lamports:10_000_000,owner:policy.provider,data,executable:false});
      };
      publish(source.key,7,ratio?6_000_000_000n:3_000_000_000n,f.baseMint);
      if(ratio)publish(secondary,8,2_000_000_000n,f.quoteMint);
      const writer=new DuskWrite(createDuskProgram({provider:program.provider}));
      const ix=await writer.addLiquidityInstruction({market:f.market,owner:payer.publicKey,
        baseMint:f.baseMint,quoteMint:f.quoteMint,srlpMint:f.srlpMint,...accounts,
        baseDepositAmount:100_000,quoteDepositAmount:200_000,minSrlpAmount:1});
      const unchanged=[f.market,f.baseReserveVault,f.quoteReserveVault,f.srlpMint,accounts.ownerBaseAccount,accounts.ownerQuoteAccount];
      const before=unchanged.map(k=>Buffer.from(svm.getAccount(k)!.data));
      const target=ratio?secondary:source.key;
      if(ratio){
        const missing=new TransactionInstruction({...ix,keys:ix.keys.filter(meta=>!meta.pubkey.equals(secondary))});
        let error:unknown;try{await connection.sendTransaction(new Transaction().add(missing),[payer]);}catch(e){error=e;}
        expect(String(error)).to.include("OracleAccountMissing");svm.expireBlockhash();
      }
      const original=svm.getAccount(target)!;const stale=Buffer.from(original.data);
      stale.writeBigInt64LE(clock.unixTimestamp-61n,pyth?93:120);
      svm.setAccount(target,{...original,data:stale});
      let error:unknown;try{await connection.sendTransaction(new Transaction().add(ix),[payer]);}catch(e){error=e;}
      expect(String(error)).to.include("OracleStale");
      unchanged.forEach((k,i)=>expect(Buffer.from(svm.getAccount(k)!.data).equals(before[i])).to.equal(true));
      svm.setAccount(target,original);svm.expireBlockhash();
      await connection.sendTransaction(new Transaction().add(ix),[payer]);
      expect((await getAccount(connection as any,f.baseReserveVault)).amount).to.equal(66_666n);
      expect((await getAccount(connection as any,f.quoteReserveVault)).amount).to.equal(199_998n);
      const state=accountCoder.decode("Market",Buffer.from(svm.getAccount(f.market)!.data)) as any;
      expect(state.oracle.last_observation.price_e18.toString()).to.equal("3000000000000000000");
    }
  });

  it("rolls back market creation and its treasury fee when the initial oracle policy is invalid", async function () {
    const policy=normalizedTestOracle().policy;
    for (const oracle of [{...policy,lambdaBps:10_000},{...policy,adjustmentCapNad:new BN(1_000_000_000)},
      {...policy,provider:PublicKey.default},{...policy,baseFeedId:Array(32).fill(0)}]) {
      await initializeFinalMarket(203,marketConfig(),oracle,"InvalidMarketConfig");
    }
  });

  it("rejects an independent bootstrap price on guided creation", async function () {
    const base=await createMint(connection as any,payer,payer.publicKey,null,6);
    const quote=await createMint(connection as any,payer,payer.publicKey,null,6);
    await initializeFinalMarketWithMints(206,base,quote,marketConfig(),6,{},6,
      normalizedTestOracle().policy,"InvalidMarketConfig",PRICE_SCALE);
  });

  it("requires a valid initial report before funding an oracle-selected market", async function () {
    const oracle=normalizedTestOracle();
    const fixture=await initializeFinalMarket(204,marketConfig(),oracle.policy);
    const accounts=await createOwnerAssetAccounts(fixture);
    const writer=new DuskWrite(createDuskProgram({provider:program.provider}));
    const instruction=await writer.addLiquidityInstruction({market:fixture.market,owner:payer.publicKey,
      baseMint:fixture.baseMint,quoteMint:fixture.quoteMint,srlpMint:fixture.srlpMint,...accounts,
      baseDepositAmount:100_000,quoteDepositAmount:200_000,minSrlpAmount:1});
    const unchanged=[fixture.market,fixture.baseReserveVault,fixture.quoteReserveVault,fixture.srlpMint,
      accounts.ownerBaseAccount,accounts.ownerQuoteAccount,accounts.ownerSrlpAccount];
    const before=unchanged.map(k=>Buffer.from(svm.getAccount(k)!.data));
    const missing=new TransactionInstruction({...instruction,keys:instruction.keys.filter(meta=>!meta.pubkey.equals(oracle.key))});
    oracle.publish(fixture);
    const feed=svm.getAccount(oracle.key)!;
    const stale=Buffer.from(feed.data);stale.writeBigInt64LE(svm.getClock().unixTimestamp-61n,120);
    svm.setAccount(oracle.key,{...feed,data:stale});
    for (const [ix,expected] of [[missing,"OracleAccountMissing"],[instruction,"OracleStale"]] as const) {
      let error:unknown;
      try {await connection.sendTransaction(new Transaction().add(ix),[payer]);} catch(e) {error=e;}
      expect(String(error)).to.include(expected);
      unchanged.forEach((k,i)=>expect(Buffer.from(svm.getAccount(k)!.data).equals(before[i])).to.equal(true));
      svm.expireBlockhash();
    }
    oracle.publish(fixture);
    await connection.sendTransaction(new Transaction().add(instruction),[payer]);
    expect((await getAccount(connection as any,accounts.ownerSrlpAccount,undefined,TOKEN_2022_PROGRAM_ID)).amount>0n).to.equal(true);
    const baseCredit=(await getAccount(connection as any,fixture.baseReserveVault)).amount;
    const quoteCredit=(await getAccount(connection as any,fixture.quoteReserveVault)).amount;
    // The caller requested a 2:1 seed; the authenticated report is 3:1.
    expect(baseCredit).to.equal(66_666n);
    expect(quoteCredit).to.equal(199_998n);
    expect((await getAccount(connection as any,accounts.ownerBaseAccount)).amount).to.equal(1_000_000n-baseCredit);
    expect((await getAccount(connection as any,accounts.ownerQuoteAccount)).amount).to.equal(2_000_000n-quoteCredit);
  });

  it("authenticates the live hLP marks when a junior exit converts", async function () {
    const oracle = normalizedTestOracle();
    const f = await addBalancedLiquidity(249, marketConfig(), {
      baseDeposit: 1_000_000_000, quoteDeposit: 3_000_000_000, minSrlp: 1,
      baseMint: 2_000_000_000, quoteMint: 4_000_000_000,
    }, 6, TOKEN_PROGRAM_ID, undefined, async fixture => oracle.publish(fixture), oracle.policy);
    await openBaseHedge(f, 2_000_000, undefined, oracle.metas);
    const sdk = createDuskProgram({ provider: program.provider });
    const tranches = new DuskTranches(sdk);
    const market = f.market, owner = payer.publicKey;
    expect((await sdk.account.market.fetch(market)).baseHlpVault.debtShares.gtn(0)).to.equal(true);
    svm.warpToSlot(svm.getClock().slot + 101n); // The report is stale throughout notice and cancellation.
    await connection.sendTransaction((await tranches.initialize({ market, payer: owner })).transaction, [payer]);
    await connection.sendTransaction((await tranches.convert({ market, owner,
      action: { kind: "enter", seniorAmount: 20_000, minimumJunior: 1 } })).transaction, [payer]);
    const request = await tranches.convert({ market, owner, action: { kind: "requestExit", juniorAmount: 10_000 } });
    await connection.sendTransaction(request.transaction, [payer]);
    await connection.sendTransaction((await tranches.convert({ market, owner, action: { kind: "cancelExit" } })).transaction, [payer]);
    svm.expireBlockhash();
    await connection.sendTransaction(new Transaction().add(...request.instructions), [payer]);
    const queued = (await sdk.account.juniorExitAccount.fetch(request.exit)).ticket;
    svm.warpToSlot(BigInt(queued.readyAt.toString()));
    const conversion = await tranches.convert({ market, owner, action: { kind: "convertExit", minimumSenior: 1 } });
    const ix = conversion.instructions[conversion.instructions.length - 1];
    const missing = new TransactionInstruction({ ...ix, keys: ix.keys.filter(meta => !meta.pubkey.equals(oracle.key)) });
    const error = await connection
      .sendTransaction(new Transaction().add(...conversion.instructions.slice(0, -1), missing), [payer])
      .then(() => undefined, String);
    expect(error).to.include("OracleAccountMissing");
    expect((await sdk.account.juniorExitAccount.fetch(request.exit)).ticket).to.deep.equal(queued);
    // The report is still stale: conversion falls back to the committed marks,
    // so an oracle outage cannot lapse the exit window.
    svm.expireBlockhash();
    const capital = (await sdk.account.market.fetch(market)).tranches;
    const redemption = queued.receipts.mul(capital.juniorReserveShares).div(capital.juniorReceiptSupply);
    const seniorBefore = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    await connection.sendTransaction(new Transaction().add(...conversion.instructions), [payer]);
    const seniorAfter = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    expect(seniorAfter - seniorBefore).to.equal(BigInt(redemption.toString()));
    expect((await sdk.account.juniorExitAccount.fetch(request.exit)).ticket.receipts.isZero()).to.equal(true);
  });

  it("authenticates permanent-seed compounding on oracle-selected markets", async function () {
    const oracle = normalizedTestOracle();
    const f = await addBalancedLiquidity(249, marketConfig(), {
      baseDeposit: 1_000_000_000,
      quoteDeposit: 3_000_000_000,
      minSrlp: 1,
      baseMint: 2_000_000_000,
      quoteMint: 4_000_000_000,
    }, 6, TOKEN_PROGRAM_ID, undefined, async fixture => oracle.publish(fixture), oracle.policy);
    const sdkProgram = createDuskProgram({ provider: program.provider });
    const tranches = new DuskTranches(sdkProgram);
    await connection.sendTransaction((await tranches.initialize({
      market: f.market,
      payer: payer.publicKey,
    })).transaction, [payer]);

    const swapAccounts = [...hlpSwapAccounts(f), ...oracle.publish(f)];
    await swapBaseForQuote(f, swapAccounts, 10_000, 1);
    await swapQuoteForBase(f, swapAccounts, 30_000, 1);
    const accrued = await sdkProgram.account.market.fetch(f.market);
    expect(accrued.baseSide.fees.junior.swapGrowthQ64.gtn(0)).to.equal(true);
    expect(accrued.quoteSide.fees.junior.swapGrowthQ64.gtn(0)).to.equal(true);

    const prepared = await tranches.compoundSeed({ market: f.market });
    expect(prepared.instruction.keys.some(meta => meta.pubkey.equals(oracle.key))).to.equal(true);
    const marketBefore = Buffer.from(svm.getAccount(f.market)!.data);
    const missing = new TransactionInstruction({
      ...prepared.instruction,
      keys: prepared.instruction.keys.filter(meta => !meta.pubkey.equals(oracle.key)),
    });
    let error: unknown;
    try {
      await connection.sendTransaction(new Transaction().add(
        ...oracleComputeBudgetInstructions(oracle.policy), missing,
      ), [payer]);
    } catch (caught) { error = caught; }
    expect(String(error)).to.include("OracleAccountMissing");
    expect(Buffer.from(svm.getAccount(f.market)!.data).equals(marketBefore)).to.equal(true);

    const feed = svm.getAccount(oracle.key)!;
    const stale = Buffer.from(feed.data);
    stale.writeBigInt64LE(svm.getClock().unixTimestamp - 61n, 120);
    svm.setAccount(oracle.key, { ...feed, data: stale });
    svm.expireBlockhash();
    error = undefined;
    try { await connection.sendTransaction(prepared.transaction, [payer]); }
    catch (caught) { error = caught; }
    expect(String(error)).to.include("OracleStale");
    expect(Buffer.from(svm.getAccount(f.market)!.data).equals(marketBefore)).to.equal(true);

    oracle.publish(f);
    svm.expireBlockhash();
    await connection.sendTransaction((await tranches.compoundSeed({ market: f.market })).transaction, [payer]);
    const compounded = await sdkProgram.account.market.fetch(f.market);
    expect(compounded.tranches.juniorReserveShares.gt(accrued.tranches.juniorReserveShares)).to.equal(true);
  });

  it("harvests accrued yield on oracle markets through a feed outage", async function () {
    const oracle = normalizedTestOracle();
    const f = await addBalancedLiquidity(250, marketConfig(), {
      baseDeposit: 1_000_000_000,
      quoteDeposit: 3_000_000_000,
      minSrlp: 1,
      baseMint: 2_000_000_000,
      quoteMint: 4_000_000_000,
    }, 6, TOKEN_PROGRAM_ID, undefined, async fixture => oracle.publish(fixture), oracle.policy);
    const swapAccounts = [...hlpSwapAccounts(f), ...oracle.publish(f)];
    await swapBaseForQuote(f, swapAccounts, 10_000, 1);
    await swapQuoteForBase(f, swapAccounts, 30_000, 1);

    const feed = svm.getAccount(oracle.key)!;
    const stale = Buffer.from(feed.data);
    stale.writeBigInt64LE(svm.getClock().unixTimestamp - 61n, 120);
    svm.setAccount(oracle.key, { ...feed, data: stale });
    svm.expireBlockhash();
    // Priced operations stop while the feed is stale.
    let error: unknown;
    try { await swapBaseForQuote(f, swapAccounts, 10_000, 1); } catch (caught) { error = caught; }
    expect(String(error)).to.include("OracleStale");

    // Income that already accrued still pays out, with or without the feed.
    for (const [assetMint, reserveVault, recipientAssetAccount, remaining] of [
      [f.baseMint, f.baseReserveVault, f.ownerBaseAccount, []],
      [f.quoteMint, f.quoteReserveVault, f.ownerQuoteAccount, [{ pubkey: oracle.key, isSigner: false, isWritable: false }]],
    ] as const) {
      const yieldAccount = deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, assetMint, "srlp")[0];
      const before = (await getAccount(connection as any, recipientAssetAccount)).amount;
      svm.expireBlockhash();
      await connection.sendTransaction(await program.methods.harvest({ tokenKind: { srlp: {} } }).accounts({
        market: f.market, owner: payer.publicKey, caller: payer.publicKey, assetMint, lpMint: f.srlpMint,
        ownerLpAccount: f.ownerSrlpAccount, reserveVault, recipientAssetAccount, yieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).remainingAccounts([...remaining]).transaction(), [payer]);
      expect((await getAccount(connection as any, recipientAssetAccount)).amount >= before).to.equal(true);
      const state = accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(yieldAccount)!.data)) as any;
      expect(state.accrued_swap_fee_amount.toString()).to.equal("0");
    }
  });

  it("seeds from the execution-time report after a reference move, with deposit caps and min-LP protection", async function () {
    const oracle=normalizedTestOracle();
    const fixture=await initializeFinalMarket(205,marketConfig(),oracle.policy);
    const accounts=await createOwnerAssetAccounts(fixture);
    oracle.publish(fixture);
    const writer=new DuskWrite(createDuskProgram({provider:program.provider}));
    const instruction=await writer.addLiquidityInstruction({market:fixture.market,owner:payer.publicKey,
      baseMint:fixture.baseMint,quoteMint:fixture.quoteMint,srlpMint:fixture.srlpMint,...accounts,
      baseDepositAmount:100_000,quoteDepositAmount:200_000,minSrlpAmount:1});
    const feed=svm.getAccount(oracle.key)!;
    const moved=Buffer.from(feed.data);moved.writeBigUInt64LE(6_000_000_000n,104);
    svm.setAccount(oracle.key,{...feed,data:moved});
    const protectedIx=await writer.addLiquidityInstruction({market:fixture.market,owner:payer.publicKey,
      baseMint:fixture.baseMint,quoteMint:fixture.quoteMint,srlpMint:fixture.srlpMint,...accounts,
      baseDepositAmount:100_000,quoteDepositAmount:200_000,minSrlpAmount:1_000_000});
    let error:unknown;
    try {await connection.sendTransaction(new Transaction().add(protectedIx),[payer]);} catch(e) {error=e;}
    expect(String(error)).to.include("SlippageExceeded");
    expect((await getAccount(connection as any,fixture.baseReserveVault)).amount).to.equal(0n);
    svm.expireBlockhash();
    await connection.sendTransaction(new Transaction().add(instruction),[payer]);
    expect((await getAccount(connection as any,fixture.baseReserveVault)).amount).to.equal(33_333n);
    expect((await getAccount(connection as any,fixture.quoteReserveVault)).amount).to.equal(199_998n);
  });

  it("makes the Dusk transfer hook immutable on production LP mints", async function () {
    const fixture = await initializeFinalMarket(94);
    const mint = await getMint(connection as any, fixture.srlpMint, undefined, TOKEN_2022_PROGRAM_ID);
    const hook = getTransferHook(mint);
    expect(hook).to.not.equal(null);
    // Token-2022 stores `OptionalNonZeroPubkey::None` as 32 zero bytes. The
    // spl-token 0.4.x JS decoder exposes those bytes as PublicKey.default
    // rather than mapping them back to `null`.
    expect(hook!.authority.equals(PublicKey.default)).to.equal(true);
    expect(hook!.programId.equals(DUSK_PROGRAM_ID)).to.equal(true);

    let rejection: unknown;
    try {
      await connection.sendTransaction(
        new Transaction().add(
          createUpdateTransferHookInstruction(
            fixture.srlpMint,
            payer.publicKey,
            REFERRAL_TRANSFER_HOOK_PROGRAM_ID,
            [],
            TOKEN_2022_PROGRAM_ID
          )
        ),
        [payer]
      );
    } catch (error) {
      rejection = error;
    }
    expect(rejection).to.not.equal(undefined);

    const unchangedMint = await getMint(connection as any, fixture.srlpMint, undefined, TOKEN_2022_PROGRAM_ID);
    const unchangedHook = getTransferHook(unchangedMint);
    expect(unchangedHook).to.not.equal(null);
    expect(unchangedHook!.authority.equals(PublicKey.default)).to.equal(true);
    expect(unchangedHook!.programId.equals(DUSK_PROGRAM_ID)).to.equal(true);
  });

  it("binds the market address to its creator and configuration", async function () {
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const quoteMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    // A front-runner cannot create the market at the address another creator
    // prepared LP mints for, because that address hashes the other creator.
    const otherCreatorHash = Buffer.from(await marketParamsHash(program.coder, {
      creator: Keypair.generate().publicKey,
      config: marketConfig(),
      operatorInterestShareBps: 0,
      oracle: null,
      bootstrapPriceE18: 0,
      launchFeeProgressOffset: 0,
    }));
    await initializeFinalMarketWithMints(0, baseMint, quoteMint, marketConfig(), 6, {}, 6, null,
      "InvalidParamsHash", 0, otherCreatorHash);
    // Nor can a creator reuse its own address with a different configuration.
    const changed = marketConfig();
    changed.swapFeeBps += 1;
    await initializeFinalMarketWithMints(0, baseMint, quoteMint, changed, 6, {}, 6, null,
      "InvalidParamsHash", 0, await creationParamsHash());
  });

  it("rejects duplicate hLP mints before their vault and yield namespaces can become market state", async function () {
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const quoteMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const paramsSeed = 43;
    const paramsHash = await creationParamsHash();
    const [market] = deriveMarketAddress(baseMint, quoteMint, paramsHash);
    const sharedHlpMint = await createHookedLpMint(market, 6);
    const srlpMint = await createHookedLpMint(market, 6, undefined, "srLP");

    const baseHlpSrlpVault = deriveHlpSrlpVaultAddress(market, sharedHlpMint, srlpMint)[0];
    const quoteHlpSrlpVault = deriveHlpSrlpVaultAddress(market, sharedHlpMint, srlpMint)[0];
    expect(baseHlpSrlpVault.equals(quoteHlpSrlpVault)).to.equal(true);

    const baseClassBaseYield = deriveYieldAccountAddress(
      market,
      payer.publicKey,
      sharedHlpMint,
      baseMint,
      "hlp"
    )[0];
    const quoteClassBaseYield = deriveYieldAccountAddress(
      market,
      payer.publicKey,
      sharedHlpMint,
      baseMint,
      "hlp"
    )[0];
    expect(baseClassBaseYield.equals(quoteClassBaseYield)).to.equal(true);

    let rejection: unknown;
    try {
      await initializeFinalMarketWithMints(paramsSeed, baseMint, quoteMint, marketConfig(), 6, {
        srlpMint,
        baseHlpMint: sharedHlpMint,
        quoteHlpMint: sharedHlpMint,
      });
    } catch (error) {
      rejection = error;
    }

    expect(rejection).to.not.equal(undefined);
    expect(String(rejection)).to.include("InvalidLpMintKey");
    expect(svm.getAccount(market)).to.equal(null);
    expect(svm.getAccount(baseHlpSrlpVault)).to.equal(null);
    expect(svm.getAccount(baseClassBaseYield)).to.equal(null);
  });

  for (const [swapBps, interestBps] of [[null, null], [0, null], [125, 250], [4_999, null]] as const) {
    it(`initializes the Dusk futarchy authority with shares ${swapBps ?? "default"}/${interestBps ?? "default"}`, async function () {
      const { isolatedSvm, isolatedConnection, isolatedPayer, isolatedProgram } =
        await createIsolatedProgram();
      const [isolatedFutarchyAuthority] = deriveFutarchyAuthorityAddress();
      const [programData] = PublicKey.findProgramAddressSync(
        [DUSK_PROGRAM_ID.toBuffer()],
        BPF_LOADER_UPGRADEABLE_PROGRAM_ID
      );
      const programDataBytes = upgradeableProgramData(isolatedPayer.publicKey);
      isolatedSvm.setAccount(programData, {
        lamports: Number(isolatedSvm.minimumBalanceForRentExemption(BigInt(programDataBytes.length))),
        data: new Uint8Array(programDataBytes),
        owner: BPF_LOADER_UPGRADEABLE_PROGRAM_ID,
        executable: false,
        rentEpoch: 0,
      });

      const futarchyTreasury = Keypair.generate().publicKey;
      const buybacksVault = Keypair.generate().publicKey;
      const tx = await isolatedProgram.methods
        .initFutarchyAuthority({
          authority: isolatedPayer.publicKey,
          swapBps,
          interestBps,
          maxReferralInterestShareBps: 2_500,
          futarchyTreasury,
          buybacksVault,
          teamTreasury: isolatedPayer.publicKey,
          stakingVault: isolatedPayer.publicKey,
          feeAuctionAcceptedMint: NATIVE_MINT,
          buybackAuctionAcceptedMint: NATIVE_MINT,
        })
        .accounts({
          deployer: isolatedPayer.publicKey,
          futarchyAuthority: isolatedFutarchyAuthority,
          programData,
          systemProgram: SystemProgram.programId,
        })
        .transaction();
      await isolatedConnection.sendTransaction(tx, [isolatedPayer]);
      trackV2Instruction("initFutarchyAuthority", this.test?.title);

      const authorityAccount = isolatedSvm.getAccount(isolatedFutarchyAuthority);
      expect(authorityAccount).to.not.equal(null);
      const authority = accountCoder.decode(
        "FutarchyAuthority",
        Buffer.from(authorityAccount!.data)
      ) as any;
      expect(authority.authority.toString()).to.equal(isolatedPayer.publicKey.toString());
      expect(authority.revenue_share.swap_bps).to.equal(swapBps ?? DEFAULT_PROTOCOL_REVENUE_SHARE_BPS);
      expect(authority.revenue_share.interest_bps).to.equal(interestBps ?? DEFAULT_PROTOCOL_REVENUE_SHARE_BPS);
      // Each auction lane pays its v1 revenue wallet in full.
      expect(authority.fee_auction.recipients.treasury.toString()).to.equal(futarchyTreasury.toString());
      expect(authority.buyback_auction.recipients.treasury.toString()).to.equal(buybacksVault.toString());
      expect(authority.fee_auction.recipients.treasury_bps).to.equal(10_000);
      expect(authority.buyback_auction.recipients.treasury_bps).to.equal(10_000);
      // The verified deployer is the only guardian at init.
      expect(authority.guardians.keys.map(String)).to.deep.equal([
        isolatedPayer.publicKey.toString(),
        ...Array(4).fill(PublicKey.default.toString()),
      ]);

      const update = await isolatedProgram.methods
        .updateProtocolRevenue({
          swapBps: 1_500,
          interestBps: 0,
          maxReferralInterestShareBps: null,
          protocolAuctionSplit: null,
        })
        .accounts({
          authoritySigner: isolatedPayer.publicKey,
          futarchyAuthority: isolatedFutarchyAuthority,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction();
      await isolatedConnection.sendTransaction(update, [isolatedPayer]);
      const updated = accountCoder.decode(
        "FutarchyAuthority",
        Buffer.from(isolatedSvm.getAccount(isolatedFutarchyAuthority)!.data)
      ) as any;
      expect(updated.revenue_share.swap_bps).to.equal(1_500);
      expect(updated.revenue_share.interest_bps).to.equal(0);

      // The protocol's swap share stays below half: 5,000 bps is refused.
      const refusedUpdate = await isolatedProgram.methods
        .updateProtocolRevenue({
          swapBps: 5_000,
          interestBps: null,
          maxReferralInterestShareBps: null,
          protocolAuctionSplit: null,
        })
        .accounts({
          authoritySigner: isolatedPayer.publicKey,
          futarchyAuthority: isolatedFutarchyAuthority,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction();
      let refusedError: unknown;
      try { await isolatedConnection.sendTransaction(refusedUpdate, [isolatedPayer]); } catch (error) { refusedError = error; }
      expect(String(refusedError)).to.include("InvalidSwapFeeBps");
      const unchanged = accountCoder.decode(
        "FutarchyAuthority",
        Buffer.from(isolatedSvm.getAccount(isolatedFutarchyAuthority)!.data)
      ) as any;
      expect(unchanged.revenue_share.swap_bps).to.equal(1_500);
    });
  }

  it("refuses to initialize the Dusk futarchy authority with a swap share of half or more", async function () {
    const { isolatedSvm, isolatedConnection, isolatedPayer, isolatedProgram } =
      await createIsolatedProgram();
    const [isolatedFutarchyAuthority] = deriveFutarchyAuthorityAddress();
    const [programData] = PublicKey.findProgramAddressSync(
      [DUSK_PROGRAM_ID.toBuffer()],
      BPF_LOADER_UPGRADEABLE_PROGRAM_ID
    );
    const programDataBytes = upgradeableProgramData(isolatedPayer.publicKey);
    isolatedSvm.setAccount(programData, {
      lamports: Number(isolatedSvm.minimumBalanceForRentExemption(BigInt(programDataBytes.length))),
      data: new Uint8Array(programDataBytes),
      owner: BPF_LOADER_UPGRADEABLE_PROGRAM_ID,
      executable: false,
      rentEpoch: 0,
    });
    for (const swapBps of [5_000, 10_000]) {
      const tx = await isolatedProgram.methods
        .initFutarchyAuthority({
          authority: isolatedPayer.publicKey,
          swapBps,
          interestBps: null,
          maxReferralInterestShareBps: 2_500,
          futarchyTreasury: Keypair.generate().publicKey,
          buybacksVault: Keypair.generate().publicKey,
          teamTreasury: isolatedPayer.publicKey,
          stakingVault: isolatedPayer.publicKey,
          feeAuctionAcceptedMint: NATIVE_MINT,
          buybackAuctionAcceptedMint: NATIVE_MINT,
        })
        .accounts({
          deployer: isolatedPayer.publicKey,
          futarchyAuthority: isolatedFutarchyAuthority,
          programData,
          systemProgram: SystemProgram.programId,
        })
        .transaction();
      let initError: unknown;
      try { await isolatedConnection.sendTransaction(tx, [isolatedPayer]); } catch (error) { initError = error; }
      expect(String(initError)).to.include("InvalidSwapFeeBps");
      expect(isolatedSvm.getAccount(isolatedFutarchyAuthority)).to.equal(null);
    }
  });

  for (const [baseDecimals, quoteDecimals, token2022, concentrated, groupedUi] of [
    [12, 6, false, false],
    [6, 12, true, false],
    [18, 18, false, false],
    [255, 255, true, false],
    [12, 6, false, true],
    [6, 12, true, true],
    [18, 18, false, true],
    [6, 6, true, false, true],
    [6, 6, true, true, true],
  ] as const) {
    it(`preserves ${groupedUi ? "grouped UI-amount" : "high-decimal"} ${baseDecimals}/${quoteDecimals} ${concentrated ? "concentrated" : "CPMM"} liquidity, swaps, and hLP accounting`, async function () {
      const precision = Math.max(MIN_AMOUNT_DECIMALS, baseDecimals, quoteDecimals);
      const baseDeposit = 1_000_000_000_000_000n / 10n ** BigInt(precision - baseDecimals);
      const quoteDeposit = 1_000_000_000_000_000n / 10n ** BigInt(precision - quoteDecimals);
      const assetProgram = token2022 ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
      const config = marketConfig();
      const highDecimalConcentrated = concentrated && precision > 9;
      if (concentrated) {
        config.amm.peakAmplificationNad = new BN("4000000000");
        config.amm.coreHalfWidthBps = 100;
        config.amm.fadeWidthBps = 400;
        if (highDecimalConcentrated)
          config.amm.divergenceFeeCoefficientNad = new BN("10000000000");
      }
      const fixture = await addBalancedLiquidity(181, {
        ...config,
        swapFeeBps: 30,
        divergenceFeeShareCapBps: highDecimalConcentrated ? 2_000 : 0,
        volatilityFeeShareCapBps: 0,
      }, {
        baseDeposit,
        quoteDeposit,
        minSrlp: 1,
        baseMint: baseDeposit * 4n,
        quoteMint: quoteDeposit * 4n,
      }, { base: baseDecimals, quote: quoteDecimals }, assetProgram, groupedUi ? await createGroupedUiAssets() : undefined);
      const hedge = await openBaseHedge(fixture, Number(baseDeposit / 20n));
      for (let round = 0n; round < 3n; round++) {
        const outwardSwap = await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), baseDeposit / (100n + round), 1);
        if (highDecimalConcentrated && round === 0n) {
          const swapEvent = cpiEvent(outwardSwap.transaction, "swapExecuted");
          expect(BigInt(swapEvent.divergenceFee.toString()) > 0n).to.equal(true);
        }
        await swapQuoteForBase(fixture, hlpSwapAccounts(fixture), Number(quoteDeposit / (100n + round)), 1);
      }

      const hlp = await getAccount(connection as any, hedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID);
      const exitHlp = await program.methods.withdrawSingleSided({
        hlpAmount: new BN(hlp.amount.toString()),
        minTargetAmountOut: new BN(1),
      }).accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount,
        baseYieldAccount: hedge.baseYieldAccount,
        quoteYieldAccount: hedge.quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      }).transaction();
      await connection.sendTransaction(exitHlp, [payer]);
      // The whole pool leaves next; the breaker would spread that over days.
      standOutflowBalances(fixture.market);
      const srlp = await getAccount(connection as any, fixture.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID);
      const exitSrlp = await program.methods.removeLiquidity({
        srlpAmount: new BN(srlp.amount.toString()),
        minBaseAmountOut: new BN(1),
        minQuoteAmountOut: new BN(1),
      }).accounts({
        market: fixture.market,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerBaseAccount: fixture.ownerBaseAccount,
        ownerQuoteAccount: fixture.ownerQuoteAccount,
        ownerSrlpAccount: fixture.ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(fixture.market, payer.publicKey, fixture.srlpMint, fixture.baseMint, "srlp")[0],
        quoteYieldAccount: deriveYieldAccountAddress(fixture.market, payer.publicKey, fixture.srlpMint, fixture.quoteMint, "srlp")[0],
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      }).transaction();
      await connection.sendTransaction(exitSrlp, [payer]);

      const decoded = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
      const srlpMint = await getMint(connection as any, fixture.srlpMint, undefined, TOKEN_2022_PROGRAM_ID);
      for (const [side, vault] of [
        [decoded.base_side, fixture.baseReserveVault],
        [decoded.quote_side, fixture.quoteReserveVault],
      ] as const) {
        const custody = await getAccount(connection as any, vault, undefined, assetProgram);
        expect(custody.amount).to.equal(BigInt(side.reserves.cash_reserve.toString()) + BigInt(side.reserves.protected_recenter_reserve.toString()) + BigInt(side.fees.swap_fee_custody_balance.toString()));
        // The common denominator also contains burned senior dust and the permanent junior seed.
        expect(BigInt(side.shares.srlp_supply.toString())).to.equal(srlpMint.supply + 1_000n + BigInt(decoded.tranches.junior_reserve_shares.toString()));
      }
      expect(decoded.debt.fixed_base_shares.toString()).to.equal("0");
      expect(decoded.debt.fixed_quote_shares.toString()).to.equal("0");
      expect(decoded.base_hlp_vault.hlp_supply.toString()).to.equal("0");
      expect(decoded.base_hlp_vault.srlp_shares.toString()).to.equal("0");
      expect((await getAccount(connection as any, hedge.hlpSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
      expect((await getAccount(connection as any, fixture.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
    });
  }

  it("adds balanced liquidity and mints floating srLP shares", async function () {
    const fixture = await addBalancedLiquidity(43);
    trackV2Instruction("addLiquidity", this.test?.title);

    const srlpAccount = await getAccount(
      connection as any,
      fixture.ownerSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(srlpAccount.amount).to.equal(140_280n);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(100_000);
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.equal(200_000);
    expect(decoded.base_side.shares.srlp_supply.toNumber()).to.equal(141_421);
    expect(decoded.quote_side.shares.srlp_supply.toNumber()).to.equal(141_421);
  });

  it("rejects a first hLP deposit that would not borrow one opposite atom", async function () {
    // One base atom buys far less than one srLP share in this pool, and about
    // a million base atoms back one quote atom of debt. Every deposit first
    // pays 2,000,002 for settlement rounding: one atom of each mint to senior
    // and as much to junior.
    const f = await addBalancedLiquidity(331, marketConfig(), {
      baseDeposit: 1_000_000_000_000n,
      quoteDeposit: 1_000_000n,
      minSrlp: 1n,
      baseMint: 2_000_000_000_000n,
      quoteMint: 2_000_000n,
    });
    const ownerBaseHlpAccount = await createToken2022Ata(f.baseHlpMint, payer.publicKey);
    const hlpSupply = () => BigInt((accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any)
      .base_hlp_vault.hlp_supply.toString());
    let error: unknown;
    try { await openBaseHedge(f, 1, ownerBaseHlpAccount); } catch (e) { error = e; }
    expect(String(error)).to.include("HlpFirstDepositTooSmall");
    expect(hlpSupply()).to.equal(0n);
    expect((await getAccount(connection as any, ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);

    // A deposit that borrows opens the vault, and later entries still price against it.
    svm.expireBlockhash();
    await openBaseHedge(f, 4_000_002, ownerBaseHlpAccount);
    expect(hlpSupply()).to.equal(4_000_002n);
    svm.expireBlockhash();
    await openBaseHedge(f, 3_000_002, ownerBaseHlpAccount);
    expect(hlpSupply() > 4_000_002n).to.equal(true);
    trackV2Instruction("depositSingleSided", this.test?.title);
  });

  it("converts senior to junior, charges notice fees, and converts only during the exercise window", async function () {
    const f = await addBalancedLiquidity(245);
    const sdkProgram = createDuskProgram({ provider: program.provider });
    const tranches = new DuskTranches(sdkProgram);
    const initial = await sdkProgram.account.market.fetch(f.market);
    const seniorBefore = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const seedBacking = BigInt(initial.tranches.juniorReserveShares.toString());
    const seedReceipts = BigInt(initial.tranches.permanentReceipts.toString());
    expect(seedBacking).to.equal(141n);
    expect(seedReceipts).to.equal(1_000n);
    const minted = 20_000n * seedReceipts / seedBacking;
    const redemption = 9_950n * (seedBacking + 20_000n) / (seedReceipts + minted);
    const init = await tranches.initialize({ market: f.market, payer: payer.publicKey });
    await connection.sendTransaction(init.transaction, [payer]);
    trackV2Instruction("initializeJunior", this.test?.title);
    const mint = await getMint(connection as any, init.juniorMint, undefined, TOKEN_2022_PROGRAM_ID);
    const hook = getTransferHook(mint)!;
    expect(hook.programId.equals(DUSK_PROGRAM_ID)).to.equal(true);
    expect(hook.authority.equals(PublicKey.default)).to.equal(true);
    const enter = await tranches.convert({ market: f.market, owner: payer.publicKey,
      action: { kind: "enter", seniorAmount: 20_000, minimumJunior: 20_000 } });
    await connection.sendTransaction(enter.transaction, [payer]);
    trackV2Instruction("convertTranche", this.test?.title);
    const ownerJunior = getAssociatedTokenAddressSync(init.juniorMint, payer.publicKey, true, TOKEN_2022_PROGRAM_ID);
    expect((await getAccount(connection as any, ownerJunior, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(minted);
    expect((await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(seniorBefore - 20_000n);
    const requestSlot = svm.getClock().slot;
    const request = await tranches.convert({ market: f.market, owner: payer.publicKey,
      action: { kind: "requestExit", juniorAmount: 10_000 } });
    await connection.sendTransaction(request.transaction, [payer]);
    const queued = await sdkProgram.account.juniorExitAccount.fetch(request.exit);
    const notice = process.env.DUSK_EXPECT_SHORT_NOTICE === "1" ? 2_500n : 4_320_000n;
    expect(BigInt(queued.ticket.readyAt.toString())).to.equal(requestSlot + notice);
    expect(BigInt(queued.ticket.expiresAt.toString())).to.equal(requestSlot + notice + 864_000n);
    expect(queued.ticket.receipts.toString()).to.equal("9950");
    const afterRequest = await sdkProgram.account.market.fetch(f.market);
    expect(afterRequest.tranches.juniorReserveShares.toString()).to.equal("20141");
    expect(afterRequest.tranches.permanentReceipts.toString()).to.equal("1050");
    const early = await tranches.convert({ market: f.market, owner: payer.publicKey,
      action: { kind: "convertExit", minimumSenior: redemption } });
    let rejected = false;
    try { await connection.sendTransaction(early.transaction, [payer]); } catch { rejected = true; }
    expect(rejected).to.equal(true);
    svm.warpToSlot(BigInt(queued.ticket.readyAt.toString()));
    svm.expireBlockhash();
    const convert = await tranches.convert({ market: f.market, owner: payer.publicKey,
      action: { kind: "convertExit", minimumSenior: redemption } });
    await connection.sendTransaction(convert.transaction, [payer]);
    expect((await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(seniorBefore - 20_000n + redemption);
    const final = await sdkProgram.account.market.fetch(f.market);
    expect(final.tranches.queuedReceipts.toString()).to.equal("0");
    expect(final.baseSide.shares.srlpSupply.toString()).to.equal(initial.baseSide.shares.srlpSupply.toString());
    expect(final.baseSide.reserves.cashReserve.toString()).to.equal(initial.baseSide.reserves.cashReserve.toString());
    expect(final.quoteSide.reserves.cashReserve.toString()).to.equal(initial.quoteSide.reserves.cashReserve.toString());
    // Direct burns bypass the receipt hook. A conversion must recognize the
    // missing senior units before it checkpoints the holder in either asset.
    const seniorMint = await getMint(connection as any, f.srlpMint, undefined, TOKEN_2022_PROGRAM_ID);
    await connection.sendTransaction(new Transaction().add(createBurnCheckedInstruction(
      f.ownerSrlpAccount, f.srlpMint, payer.publicKey, 7n, seniorMint.decimals, [], TOKEN_2022_PROGRAM_ID,
    )), [payer]);
    const second = await tranches.convert({ market: f.market, owner: payer.publicKey,
      action: { kind: "requestExit", juniorAmount: 1_000 } });
    await connection.sendTransaction(second.transaction, [payer]);
    const reconciled = await sdkProgram.account.market.fetch(f.market);
    for (const side of [reconciled.baseSide, reconciled.quoteSide]) {
      expect(side.shares.forfeitedSrlpSupply.toString()).to.equal("7");
      expect(side.shares.srlpSupply.toString()).to.equal(initial.baseSide.shares.srlpSupply.toString());
    }
    const secondQueue = await sdkProgram.account.juniorExitAccount.fetch(second.exit);
    svm.warpToSlot(BigInt(secondQueue.ticket.expiresAt.toString()));
    svm.expireBlockhash();
    const expired = await tranches.convert({ market: f.market, owner: payer.publicKey,
      action: { kind: "convertExit", minimumSenior: 0 } });
    rejected = false;
    try { await connection.sendTransaction(expired.transaction, [payer]); } catch { rejected = true; }
    expect(rejected).to.equal(true);
    const cancel = await tranches.convert({ market: f.market, owner: payer.publicKey, action: { kind: "cancelExit" } });
    await connection.sendTransaction(cancel.transaction, [payer]);
    expect((await getAccount(connection as any, ownerJunior, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(minted - 10_005n);
  });

  it("cancels and replaces junior exits atomically during notice without releasing junior capital", async function () {
    const f = await addBalancedLiquidity(248);
    const sdkProgram = createDuskProgram({ provider: program.provider });
    const tranches = new DuskTranches(sdkProgram);
    const owner = payer.publicKey;
    const init = await tranches.initialize({ market: f.market, payer: owner });
    await connection.sendTransaction(init.transaction, [payer]);
    await connection.sendTransaction((await tranches.convert({ market: f.market, owner,
      action: { kind: "enter", seniorAmount: 20_000, minimumJunior: 20_000 } })).transaction, [payer]);
    const ownerJunior = getAssociatedTokenAddressSync(init.juniorMint, owner, true, TOKEN_2022_PROGRAM_ID);
    const minted = (await getAccount(connection as any, ownerJunior, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const seniorBefore = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const request = await tranches.convert({ market: f.market, owner,
      action: { kind: "requestExit", juniorAmount: 10_000 } });
    await connection.sendTransaction(request.transaction, [payer]);
    let queued = await sdkProgram.account.juniorExitAccount.fetch(request.exit);
    for (const juniorAmount of [0, 1_000]) {
      const overwrite = await tranches.convert({ market: f.market, owner,
        action: { kind: "requestExit", juniorAmount } });
      let rejected = false;
      try { await connection.sendTransaction(overwrite.transaction, [payer]); } catch { rejected = true; }
      expect(rejected).to.equal(true);
      expect((await sdkProgram.account.juniorExitAccount.fetch(request.exit)).ticket).to.deep.equal(queued.ticket);
    }
    for (const juniorAmount of [15_000, 5_000]) {
      const previousReady = BigInt(queued.ticket.readyAt.toString());
      svm.warpToSlot(previousReady - 1n);
      svm.expireBlockhash();
      const cancel = await tranches.convert({ market: f.market, owner, action: { kind: "cancelExit" } });
      const replace = await tranches.convert({ market: f.market, owner,
        action: { kind: "requestExit", juniorAmount } });
      await connection.sendTransaction(new Transaction().add(...cancel.instructions, ...replace.instructions), [payer]);
      queued = await sdkProgram.account.juniorExitAccount.fetch(request.exit);
      const current = await sdkProgram.account.market.fetch(f.market);
      expect(BigInt(queued.ticket.readyAt.toString())).to.equal(previousReady - 1n + BigInt(current.juniorExitConfig.maximumNoticeSlots.toString()));
      expect(queued.ticket.receipts.toNumber()).to.equal(juniorAmount - juniorAmount / 200);
      expect(current.tranches.queuedReceipts.toString()).to.equal(queued.ticket.receipts.toString());
      expect(current.tranches.juniorReserveShares.toString()).to.equal("20141");
      expect((await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(seniorBefore);
      for (const assetMint of [f.baseMint, f.quoteMint]) {
        const holder = await sdkProgram.account.yieldAccount.fetch(deriveYieldAccountAddress(f.market, owner, init.juniorMint, assetMint, "junior")[0]);
        expect(holder.escrowBalance.toString()).to.equal(queued.ticket.receipts.toString());
      }
      svm.warpToSlot(previousReady);
      svm.expireBlockhash();
      const premature = await tranches.convert({ market: f.market, owner, action: { kind: "convertExit", minimumSenior: 0 } });
      let rejected = false;
      try { await connection.sendTransaction(premature.transaction, [payer]); } catch { rejected = true; }
      expect(rejected).to.equal(true);
    }
    const cancel = await tranches.convert({ market: f.market, owner, action: { kind: "cancelExit" } });
    const invalid = await tranches.convert({ market: f.market, owner, action: { kind: "requestExit", juniorAmount: minted + 1n } });
    const juniorBefore = (await getAccount(connection as any, ownerJunior, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    let rejected = false;
    try { await connection.sendTransaction(new Transaction().add(...cancel.instructions, ...invalid.instructions), [payer]); } catch { rejected = true; }
    expect(rejected).to.equal(true);
    expect((await sdkProgram.account.juniorExitAccount.fetch(request.exit)).ticket).to.deep.equal(queued.ticket);
    expect((await getAccount(connection as any, ownerJunior, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(juniorBefore);
    await connection.sendTransaction(cancel.transaction, [payer]);
    expect((await sdkProgram.account.juniorExitAccount.fetch(request.exit)).ticket.receipts.isZero()).to.equal(true);
    expect((await getAccount(connection as any, ownerJunior, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(minted - 150n);
    expect((await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(seniorBefore);
  });

  it("funds and compounds the junior seed before any public junior depositor, preserving old senior income", async function () {
    const config = marketConfig();
    config.swapFeeBps = 0;
    const f = await addBalancedLiquidity(246, config, {
      baseDeposit: 1_000_000_000, quoteDeposit: 1_000_000_000,
      minSrlp: 1, baseMint: 3_000_000_000, quoteMint: 3_000_000_000,
    });
    const sdkProgram = createDuskProgram({ provider: program.provider });
    const tranches = new DuskTranches(sdkProgram);
    const yields = new DuskYield(sdkProgram, payer.publicKey);
    await connection.sendTransaction((await tranches.initialize({ market: f.market, payer: payer.publicKey })).transaction, [payer]);
    for (const debtIsBase of [true, false]) {
      const positionId = Keypair.generate().publicKey;
      const borrowPosition = deriveBorrowPositionAddress(f.market, payer.publicKey, positionId)[0];
      await connection.sendTransaction(await program.methods.depositCollateral({ positionId, depositAmount: new BN(500_000_000) }).accounts({
        market: f.market, owner: payer.publicKey, assetMint: debtIsBase ? f.quoteMint : f.baseMint,
        collateralVault: debtIsBase ? f.quoteCollateralVault : f.baseCollateralVault,
        ownerAssetAccount: debtIsBase ? f.ownerQuoteAccount : f.ownerBaseAccount,
        borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction(), [payer]);
      await connection.sendTransaction(await program.methods.borrow({ borrowAmount: new BN(100_000_000), minDebtAmountOut: new BN(0), minLiquidationCfBps: 0, referrer: null }).accounts({
        market: f.market, futarchyAuthority, owner: payer.publicKey,
        debtAssetMint: debtIsBase ? f.baseMint : f.quoteMint, collateralAssetMint: debtIsBase ? f.quoteMint : f.baseMint,
        reserveVault: debtIsBase ? f.baseReserveVault : f.quoteReserveVault,
        ownerDebtAccount: debtIsBase ? f.ownerBaseAccount : f.ownerQuoteAccount,
        borrowPosition, referralPartner: null, referralAccrual: null, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction(), [payer]);
    }
    const before = await sdkProgram.account.market.fetch(f.market);
    const seniorBefore = (await getMint(connection as any, f.srlpMint, undefined, TOKEN_2022_PROGRAM_ID)).supply;
    svm.warpToSlot(svm.getClock().slot + 30n * 24n * 60n * 60n * 1000n / 400n);
    svm.expireBlockhash();
    // Interest is credited at accrual. The senior holder's harvest accrues
    // the market and pays its share from reserve cash; the seed's share is
    // credited and waits for fundJuniorSeed.
    for (const asset of ["base", "quote"] as const) {
      const plan = await yields.buildHarvest({ market: f.market, owner: payer.publicKey, caller: payer.publicKey, kind: "srlp", asset });
      const creditBefore = (await getAccount(connection as any, plan.recipientAssetAccount)).amount;
      await connection.sendTransaction(plan.transaction, [payer]);
      const claimed = cpiEvent(plan.transaction, "yieldClaimed");
      expect(BigInt(claimed.interestAmount.toString()) > 0n).to.equal(true);
      expect(claimed.interestRemaining.toString()).to.equal("0");
      expect((await getAccount(connection as any, plan.recipientAssetAccount)).amount - creditBefore)
        .to.equal(BigInt(claimed.recipientCredit.toString()));
    }
    const accrued = await sdkProgram.account.market.fetch(f.market);
    for (const side of [accrued.baseSide, accrued.quoteSide]) {
      expect(BigInt(side.fees.ledger.credited.toString()) >= BigInt(side.fees.junior.seedInterestAmount.toString())).to.equal(true);
    }
    // Funding the seed moves its credited interest, as reserve cash allows,
    // into seed-owned custody without a token transfer.
    const seedCredits: bigint[] = [];
    const savedAuthority = svm.getAccount(futarchyAuthority)!;
    const authority = accountCoder.decode("FutarchyAuthority", Buffer.from(savedAuthority.data)) as any;
    try {
      for (const asset of ["base", "quote"] as const) {
        // The checkpoint must mirror a changed markup even in the same slot.
        const markup = asset === "base" ? 500 : 750;
        authority.revenue_share.interest_bps = markup;
        svm.setAccount(futarchyAuthority, { ...savedAuthority,
          data: new Uint8Array(await accountCoder.encode("FutarchyAuthority", authority)) });
        const funding = (await tranches.fundSeed({ market: f.market, asset })).transaction;
        await connection.sendTransaction(funding, [payer]);
        const funded = cpiEvent(funding, "juniorSeedFunded");
        expect(BigInt(funded.interestDebit.toString()) > 0n).to.equal(true);
        seedCredits.push(BigInt(funded.interestDebit.toString()));
        expect((await sdkProgram.account.market.fetch(f.market)).protocolInterestMarkupBps).to.equal(markup);
      }
    } finally {
      svm.setAccount(futarchyAuthority, savedAuthority);
    }
    trackV2Instruction("fundJuniorSeed", this.test?.title);
    const seeded = await sdkProgram.account.market.fetch(f.market);
    for (const [index, side] of [seeded.baseSide, seeded.quoteSide].entries()) {
      const before = index === 0 ? accrued.baseSide : accrued.quoteSide;
      expect(side.fees.junior.seedInterestAmount.isZero()).to.equal(true);
      expect(BigInt(side.fees.junior.seedSwapAmount.toString()) - BigInt(before.fees.junior.seedSwapAmount.toString()))
        .to.equal(seedCredits[index]);
      expect(BigInt(before.fees.ledger.credited.toString()) - BigInt(side.fees.ledger.credited.toString()))
        .to.equal(seedCredits[index]);
      expect(BigInt(before.reserves.cashReserve.toString()) - BigInt(side.reserves.cashReserve.toString()))
        .to.equal(seedCredits[index]);
    }
    await connection.sendTransaction((await tranches.compoundSeed({ market: f.market })).transaction, [payer]);
    trackV2Instruction("compoundJuniorSeed", this.test?.title);
    const compounded = await sdkProgram.account.market.fetch(f.market);
    expect(compounded.tranches.juniorReserveShares.gt(before.tranches.juniorReserveShares)).to.equal(true);
    expect(compounded.tranches.juniorReceiptSupply.eq(compounded.tranches.permanentReceipts)).to.equal(true);
    expect((await getMint(connection as any, f.srlpMint, undefined, TOKEN_2022_PROGRAM_ID)).supply).to.equal(seniorBefore);
    expect((await getMint(connection as any, compounded.juniorMint, undefined, TOKEN_2022_PROGRAM_ID)).supply).to.equal(0n);
  });

  function stageJuniorLoss(f: ResidualFixture, dust: number, totalInBase: bigint) {
    // Start this instruction test from the state after a funded credit loss.
    // The shared first-loss arithmetic is independently exercised in Rust;
    // both reserve custody and the market ledger reflect the missing tokens.
    const account = svm.getAccount(f.market)!;
    const wiped = accountCoder.decode("Market", Buffer.from(account.data)) as any;
    const burned = BigInt(wiped.tranches.junior_reserve_shares.toString()) - BigInt(dust);
    const supply = BigInt(wiped.base_side.shares.srlp_supply.toString());
    const baseLoss = (totalInBase * burned + supply - 1n) / supply;
    wiped.base_side.reserves.cash_reserve = wiped.base_side.reserves.cash_reserve.sub(new BN(baseLoss.toString()));
    wiped.base_side.reserves.live_reserve = wiped.base_side.reserves.live_reserve.sub(new BN(baseLoss.toString()));
    for (const side of [wiped.base_side, wiped.quote_side]) {
      side.shares.srlp_supply = side.shares.srlp_supply.sub(new BN(burned.toString()));
      side.fees.junior.reserve_shares = new BN(dust);
    }
    wiped.tranches.junior_reserve_shares = new BN(dust);
    const body = Buffer.alloc(account.data.length - 8);
    const size = (accountCoder as any).accountLayouts.get("Market").layout.encode(wiped, body);
    const encoded = Buffer.concat([(accountCoder as any).accountDiscriminator("Market"), body.subarray(0, size)]);
    svm.setAccount(f.market, { ...account, data: new Uint8Array(encoded) });
    const reserve = svm.getAccount(f.baseReserveVault)!;
    const data = Buffer.from(reserve.data);
    data.writeBigUInt64LE(data.readBigUInt64LE(64) - baseLoss, 64);
    svm.setAccount(f.baseReserveVault, { ...reserve, data: new Uint8Array(data) });
  }

  for (const [pricing, dust] of [["native", 0], ["oracle", 0], ["oracle", 10]] as const) {
    it(`pays the retiring junior cohort when archiving ${dust} reserve shares with ${pricing} pricing`, async function () {
      const oracle = pricing === "oracle" ? normalizedTestOracle() : undefined;
      const f = oracle
        ? await addBalancedLiquidity(247, marketConfig(), undefined, 6, TOKEN_PROGRAM_ID, undefined,
          async fixture => oracle.publish(fixture), oracle.policy)
        : await addBalancedLiquidity(247);
      const sdkProgram = createDuskProgram({ provider: program.provider });
      const tranches = new DuskTranches(sdkProgram);
      const first = await tranches.initialize({ market: f.market, payer: payer.publicKey });
      await connection.sendTransaction(first.transaction, [payer]);
      await connection.sendTransaction((await tranches.convert({ market: f.market, owner: payer.publicKey,
        action: { kind: "enter", seniorAmount: 20_000, minimumJunior: 20_000 } })).transaction, [payer]);
      const owner = payer.publicKey;
      // With dust, the holder's only income is the redemption. The wiped fixture earns a swap fee first.
      if (dust === 0) await swapBaseForQuote(f, [...hlpSwapAccounts(f), ...(oracle?.metas ?? [])], 10_000, 1);
      const request = await tranches.convert({ market: f.market, owner: payer.publicKey,
        action: { kind: "requestExit", juniorAmount: 8_000 } });
      await connection.sendTransaction(request.transaction, [payer]);
      stageJuniorLoss(f, dust, 200_000n);
      // The simulated loss moved the pool price. A live write-off observes the
      // new price; here a small swap does. A residual is redeemed only once
      // the price EMA has settled near spot.
      if (dust > 0) await swapBaseForQuote(f, [...hlpSwapAccounts(f), ...(oracle?.metas ?? [])], 10_000, 1);
      svm.warpToSlot(svm.getClock().slot + (dust > 0 ? 3_000n : 101n));
      svm.expireBlockhash();
      const before = await sdkProgram.account.market.fetch(f.market);
      const second = await tranches.initialize({ market: f.market, payer: payer.publicKey });
      expect(second.generation).to.equal(1n);
      expect(second.juniorMint.equals(first.juniorMint)).to.equal(false);
      const withoutFeed = !oracle ? second.transaction : new Transaction().add(...second.instructions.map(ix => new TransactionInstruction({
        ...ix, keys: ix.keys.filter(meta => !meta.pubkey.equals(oracle.key)),
      })));
      if (dust === 0 || !oracle) {
        await connection.sendTransaction(withoutFeed, [payer]);
      } else {
        for (const [tx, expected] of [[withoutFeed, "OracleAccountMissing"], [second.transaction, "OracleStale"]] as const) {
          const error = await connection.sendTransaction(tx, [payer]).then(() => undefined, String);
          expect(error).to.include(expected);
          expect((await sdkProgram.account.juniorCohort.fetch(first.cohort)).retired).to.equal(false);
          expect(await connection.getAccountInfo(second.juniorMint)).to.equal(null);
        }
        oracle.publish(f, 2n);
        svm.expireBlockhash();
        await connection.sendTransaction(new Transaction().add(...second.instructions), [payer]);
      }
      const after = await sdkProgram.account.market.fetch(f.market);
      expect(after.juniorMint.equals(second.juniorMint)).to.equal(true);
      expect(after.tranches.juniorReceiptSupply.isZero()).to.equal(true);
      const retired = await sdkProgram.account.juniorCohort.fetch(first.cohort);
      expect(retired.retired).to.equal(true);
      for (const [i, side] of [before.baseSide, before.quoteSide].entries()) {
        const next = [after.baseSide, after.quoteSide][i];
        const redeemed = side.reserves.cashReserve.sub(next.reserves.cashReserve);
        expect(side.shares.srlpSupply.sub(next.shares.srlpSupply).toNumber()).to.equal(dust);
        expect(redeemed.gtn(0)).to.equal(dust > 0);
        if (dust > 0) {
          const growth = retired.finalIncome[i].swapGrowthQ64.sub(side.fees.junior.swapGrowthQ64);
          const remainder = retired.finalIncome[i].swapRemainder.sub(side.fees.junior.swapRemainder);
          expect(growth.mul(before.tranches.juniorReceiptSupply).add(remainder).eq(redeemed.shln(64))).to.equal(true);
          expect(next.fees.junior.swapGrowthQ64.isZero()).to.equal(true);
        }
      }
      await connection.sendTransaction((await tranches.convert({ market: f.market, owner,
        action: { kind: "enter", seniorAmount: 1_500, minimumJunior: 500 } })).transaction, [payer]);
      const oldHolder = getAssociatedTokenAddressSync(first.juniorMint, owner, true, TOKEN_2022_PROGRAM_ID);
      const oldBalance = (await getAccount(connection as any, oldHolder, undefined, TOKEN_2022_PROGRAM_ID)).amount;
      const burn = await tranches.burnRetired({ market: f.market, owner: payer.publicKey, retiredMint: first.juniorMint, amount: oldBalance });
      await connection.sendTransaction(burn.transaction, [payer]);
      trackV2Instruction("burnRetiredJunior", this.test?.title);
      const oldYield = deriveYieldAccountAddress(f.market, owner, first.juniorMint, f.baseMint, "junior")[0];
      expect((await new DuskGet(sdkProgram).yieldAccount(oldYield)).accruedSwapFeeAmount.gtn(0)).to.equal(true);
      expect((await getMint(connection as any, first.juniorMint, undefined, TOKEN_2022_PROGRAM_ID)).supply).to.equal(0n);
      expect((await sdkProgram.account.juniorExitAccount.fetch(request.exit)).ticket.receipts.isZero()).to.equal(true);
      expect((await sdkProgram.account.market.fetch(f.market)).tranches.juniorReceiptSupply.toString()).to.equal("1500");
      expect((await getMint(connection as any, second.juniorMint, undefined, TOKEN_2022_PROGRAM_ID)).supply).to.equal(500n);
      const earnedAfter = await new DuskGet(sdkProgram).yieldAccount(oldYield);
      const creditBefore = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
      const harvest = await program.methods.harvest({ tokenKind: { junior: {} } }).accounts({
        market: f.market, owner, caller: owner, assetMint: f.baseMint, lpMint: first.juniorMint,
        ownerLpAccount: getAssociatedTokenAddressSync(first.juniorMint, owner, true, TOKEN_2022_PROGRAM_ID),
        yieldAccount: oldYield, reserveVault: f.baseReserveVault,
        recipientAssetAccount: f.ownerBaseAccount, tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).remainingAccounts([{ pubkey: first.cohort, isSigner: false, isWritable: false }]).transaction();
      await connection.sendTransaction(harvest, [payer]);
      const expectedCredit = BigInt(earnedAfter.accruedSwapFeeAmount.add(earnedAfter.accruedInterestAmount).toString());
      expect((await getAccount(connection as any, f.ownerBaseAccount)).amount - creditBefore).to.equal(expectedCredit);
      expect((await new DuskGet(sdkProgram).yieldAccount(oldYield)).accruedSwapFeeAmount.toString()).to.equal("0");
    });
  }

  it("opens liquidity gates through the one-shot launch seeding path", async function () {
    const fixture = await initializeFinalMarket(120);
    const ownerAccounts = await createOwnerAssetAccounts(fixture);

    const tx = await program.methods
      .openLiquidityGates({
        baseDepositAmount: new BN(100_000),
        quoteDepositAmount: new BN(200_000),
        minSrlpAmount: new BN(100_000),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerBaseAccount: ownerAccounts.ownerBaseAccount,
        ownerQuoteAccount: ownerAccounts.ownerQuoteAccount,
        ownerSrlpAccount: ownerAccounts.ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.baseMint,
          "srlp"
        )[0],
        quoteYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.quoteMint,
          "srlp"
        )[0],
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("openLiquidityGates", this.test?.title);

    const ownerSrlp = await getAccount(
      connection as any,
      ownerAccounts.ownerSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(ownerSrlp.amount).to.equal(140_280n);
  });

  it("previews a funded two-hLP market across quiet intervals", async function () {
    const fixture = await addBalancedLiquidity(215, marketConfig(), {
      baseDeposit: 100_000_000_000n, quoteDeposit: 200_000_000_000n,
      minSrlp: 1, baseMint: 1_000_000_000_000n, quoteMint: 2_000_000_000_000n,
    });
    const tranches = new DuskTranches(createDuskProgram({ provider: program.provider }));
    await connection.sendTransaction((await tranches.initialize({ market: fixture.market, payer: payer.publicKey })).transaction, [payer]);
    const senior = (await getAccount(connection as any, fixture.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    await connection.sendTransaction((await tranches.convert({ market: fixture.market, owner: payer.publicKey,
      action: { kind: "enter", seniorAmount: senior / 4n, minimumJunior: 1n } })).transaction, [payer]);
    // This fixture opens a vault at exactly the day's hLP funding limit; lift it.
    rewriteMarket(fixture.market, (market) => { market.hlp_funding_limit.max_daily_bps = 65_535; });
    await openBaseHedge(fixture, 20_000_000_000);
    await openQuoteHedge(fixture, 40_000_000_000);
    const market = fixture.market;
    const data = Buffer.from(svm.getAccount(market)!.data);
    const state = accountCoder.decode("Market", data) as any;
    expect(BigInt(state.base_hlp_vault.debt_shares.toString()) > 0n).to.equal(true);
    expect(BigInt(state.quote_hlp_vault.debt_shares.toString()) > 0n).to.equal(true);
    const snapshot = { sourceSlot: svm.getClock().slot, unixTimestamp: svm.getClock().unixTimestamp };
    const budget = new ComputeBudget();
    budget.computeUnitLimit = 1_400_000n;
    const isolated = createLiteSvm(budget);
    isolated.addProgramFromFile(DUSK_PROGRAM_ID, DUSK_TEST_BINARY);
    isolated.airdrop(payer.publicKey, BigInt(LAMPORTS_PER_SOL));
    const instruction = await program.methods.previewMarket().accounts({ market }).instruction();
    for (const days of [0, 1, 30, 365, 3650]) {
      isolated.setAccount(market, { owner: DUSK_PROGRAM_ID, executable: false, lamports: 1_000_000_000, data });
      const clock = isolated.getClock();
      clock.slot = BigInt(snapshot.sourceSlot) + BigInt(days) * 432_000n;
      clock.unixTimestamp = BigInt(snapshot.unixTimestamp) + BigInt(days) * 86_400n;
      isolated.setClock(clock);
      isolated.expireBlockhash();
      const transaction = new Transaction().add(
        ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }),
        ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }), instruction,
      );
      transaction.feePayer = payer.publicKey;
      transaction.recentBlockhash = isolated.latestBlockhash();
      transaction.sign(payer);
      const result = isolated.sendTransaction(transaction) as any;
      if (typeof result.err === "function") throw new Error(`Quiet interval ${days}: ${String(result.err())}\n${result.meta().logs().join("\n")}`);
      const returned = result.returnData();
      expect(new PublicKey(returned.programId()).equals(DUSK_PROGRAM_ID)).to.equal(true);
      const preview = decodePreviewMarketReturnData(Buffer.from(returned.data()));
      expect(preview.slot.toString()).to.equal(clock.slot.toString());
      expect(BigInt(preview.base.borrowAprNad.toString()) >= 10_000_000n).to.equal(true);
      expect(BigInt(preview.quote.borrowAprNad.toString()) >= 10_000_000n).to.equal(true);
      recordTransactionComputeUnits(transaction, BigInt(result.computeUnitsConsumed()));
    }
    trackV2Instruction("previewMarket", this.test?.title);
  });

  it("returns typed preview data for market state and swap quotes", async function () {
    const fixture = await addBalancedLiquidity(60);

    const marketPreview = decodePreviewMarketReturnData(
      await simulateReturnData(
        await program.methods
          .previewMarket()
          .accounts({
            market: fixture.market,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewMarket", this.test?.title);

    expect(marketPreview.base.liveReserve.toNumber()).to.equal(100_000);
    expect(marketPreview.quote.liveReserve.toNumber()).to.equal(200_000);
    expect(marketPreview.base.srlpSupply.toNumber()).to.equal(141_421);
    expect(marketPreview.quote.srlpSupply.toNumber()).to.equal(141_421);
    expect(marketPreview.base.spotPriceE18.toString()).to.equal("2000000000000000000");
    expect(marketPreview.quote.spotPriceE18.toString()).to.equal("500000000000000000");

    const addLiquidityPreview = decodePreviewAddLiquidityReturnData(
      await simulateReturnData(
        await program.methods
          .previewAddLiquidity({
            baseDepositAmount: new BN(10_000),
            quoteDepositAmount: new BN(50_000),
          })
          .accounts({
            market: fixture.market,
            baseMint: fixture.baseMint,
            quoteMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewAddLiquidity", this.test?.title);

    expect(addLiquidityPreview.requestedBaseAmount.toNumber()).to.equal(10_000);
    expect(addLiquidityPreview.requestedQuoteAmount.toNumber()).to.equal(50_000);
    expect(addLiquidityPreview.baseTransferAmount.toNumber()).to.equal(10_000);
    expect(addLiquidityPreview.quoteTransferAmount.toNumber()).to.equal(20_000);
    expect(addLiquidityPreview.baseReserveCredit.toNumber()).to.equal(10_000);
    expect(addLiquidityPreview.quoteReserveCredit.toNumber()).to.equal(20_000);
    expect(addLiquidityPreview.unusedQuoteAmount.toNumber()).to.equal(30_000);
    expect(addLiquidityPreview.srlpAmount.toNumber()).to.equal(14_142);

    const swapPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({
            exactAssetIn: new BN(1_000),
          })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewSwap", this.test?.title);

    expect(swapPreview.assetIn).to.deep.equal({ base: {} });
    expect(swapPreview.assetOut).to.deep.equal({ quote: {} });
    expect(swapPreview.reserveCredit.toNumber()).to.equal(1_000);
    expect(swapPreview.baseFeeDebit.toNumber()).to.equal(3);
    expect(swapPreview.claimableFeeCredit.toNumber()).to.equal(3);
    expect(swapPreview.amountInForQuote.toNumber()).to.equal(997);
    expect(swapPreview.amountOut.toNumber()).to.equal(1_974);
    expect(swapPreview.outputTransferFee.toNumber()).to.equal(0);
    expect(swapPreview.netAmountOut.toNumber()).to.equal(1_974);
    expect(swapPreview.reserveInLiveReserve.toNumber()).to.equal(100_997);
    expect(swapPreview.reserveOutLiveReserve.toNumber()).to.equal(198_026);
  });

  // About 36.5 days of slots: enough for the fixtures' 5,000-atom quote debt
  // to accrue whole interest atoms, so the swap's own refresh commits one.
  const SWAP_ACCRUAL_SLOTS = 7_884_000n;

  it("records the post-swap market in the swap event after an interest accrual", async function () {
    const fixture = await addBalancedLiquidity(140);
    await protectionBorrow(fixture);
    svm.warpToSlot(svm.getClock().slot + SWAP_ACCRUAL_SLOTS);
    svm.expireBlockhash();
    const before = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    const pricesBefore = decodePreviewMarketReturnData(
      await simulateReturnData(await program.methods.previewMarket().accounts({ market: fixture.market }).transaction())
    ) as any;

    const { transaction } = await swapBaseForQuote(fixture);
    const swap = cpiEvent(transaction, "swapExecuted");
    const state = await expectSwapMarketState(swap, fixture.market);

    // The swap's own refresh accrued the quote debt before trading.
    const accruals = cpiEvents(transaction)
      .filter((event) => event.name === "borrowInterestAccrued")
      .map((event) => event.data);
    expect(accruals).to.have.length(1);
    expect(accruals[0].assetSide).to.equal(1);
    expect(accruals[0].toSlot.toString()).to.equal(swap.slot.toString());
    expect(accruals[0].borrowIndexAfterNad.toString()).to.equal(state.debt.quote_borrow_index_nad.toString());

    // Selling base lowers its price. Only the fee asset's swap-fee index moves.
    expect(BigInt(swap.base.spotPriceE18.toString()) < BigInt(pricesBefore.base.spotPriceE18.toString())).to.equal(
      true
    );
    const [feeSide, otherSide] = swap.feeAssetSide === 0 ? (["base", "quote"] as const) : (["quote", "base"] as const);
    const sidesBefore = { base: before.base_side, quote: before.quote_side };
    expect(
      BigInt(swap[feeSide].swapFeeGrowthIndexQ64.toString()) >
        BigInt(sidesBefore[feeSide].fees.swap_fee_growth_index_q64.toString())
    ).to.equal(true);
    expect(swap[otherSide].swapFeeGrowthIndexQ64.toString()).to.equal(
      sidesBefore[otherSide].fees.swap_fee_growth_index_q64.toString()
    );
  });

  it("records the post-swap market in the swap event with an active hLP", async function () {
    const fixture = await addBalancedLiquidity(141);
    await openBaseHedge(fixture);
    await protectionBorrow(fixture);
    svm.warpToSlot(svm.getClock().slot + SWAP_ACCRUAL_SLOTS);
    svm.expireBlockhash();

    const { transaction } = await swapQuoteForBase(fixture, hlpSwapAccounts(fixture));
    await expectSwapMarketState(cpiEvent(transaction, "swapExecuted"), fixture.market);
  });

  it("previews and seeds small concentrated pools with matching curve validation", async function () {
    const cases = [
      // The failing devnet pool uses six-decimal base and nine-decimal quote.
      { baseDecimals: 6, quoteDecimals: 9, base: 10_000, quote: 100_000_000 },
      { baseDecimals: 6, quoteDecimals: 9, base: 10_000, quote: 1_000_000 },
      { baseDecimals: 6, quoteDecimals: 9, base: 100_000, quote: 10_000_000 },
      { baseDecimals: 9, quoteDecimals: 6, base: 10_000_000, quote: 100_000 },
      { baseDecimals: 12, quoteDecimals: 9, base: 10_000_000_000, quote: 100_000_000 },
      // A positive price and LP quote cannot make collapsed boundaries executable.
      // One atom of a twelve-decimal mint is one internal amount unit.
      { baseDecimals: 12, quoteDecimals: 12, base: 1, quote: 1_000_000_000, error: "InvalidMarketConfig" },
      // Nine-decimal atoms span a thousand internal units, leaving distinct curve boundaries.
      { baseDecimals: 9, quoteDecimals: 9, base: 1, quote: 1_000_000_000 },
      // LP output alone is nonzero, but the initial price, 1e-16 quote per
      // base, is below the supported launch range of 1e-12 to 1e12.
      { baseDecimals: 6, quoteDecimals: 9, base: 10_000_000_000_000, quote: 1, error: "LaunchPriceOutOfRange" },
    ];
    for (const [index, testCase] of cases.entries()) {
      const config = marketConfig();
      config.amm.peakAmplificationNad = new BN(3_000_000_000);
      config.amm.coreHalfWidthBps = 250;
      config.amm.fadeWidthBps = 500;
      const baseMint = await createMint(connection as any, payer, payer.publicKey, null, testCase.baseDecimals);
      const quoteMint = await createMint(connection as any, payer, payer.publicKey, null, testCase.quoteDecimals);
      const fixture = await initializeFinalMarketWithMints(220 + index, baseMint, quoteMint, config,
        testCase.baseDecimals, {}, testCase.quoteDecimals);
      const owner = await createOwnerAssetAccounts(fixture, testCase.base * 2, testCase.quote * 2);
      const accounts = {
        market: fixture.market, futarchyAuthority, owner: payer.publicKey,
        baseMint, quoteMint, srlpMint: fixture.srlpMint,
        baseReserveVault: fixture.baseReserveVault, quoteReserveVault: fixture.quoteReserveVault,
        ...owner,
        baseYieldAccount: deriveYieldAccountAddress(fixture.market, payer.publicKey, fixture.srlpMint, baseMint, "srlp")[0],
        quoteYieldAccount: deriveYieldAccountAddress(fixture.market, payer.publicKey, fixture.srlpMint, quoteMint, "srlp")[0],
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      };
      const args = { baseDepositAmount: new BN(testCase.base), quoteDepositAmount: new BN(testCase.quote) };
      const previewTx = () => program.methods.previewAddLiquidity(args)
        .accounts({ market: fixture.market, baseMint, quoteMint }).transaction();
      const addTx = (minimum: anchor.BN) => program.methods.addLiquidity({ ...args, minSrlpAmount: minimum })
        .accounts(accounts).transaction();
      if (testCase.error) {
        const before = Buffer.from(svm.getAccount(fixture.market)!.data);
        for (const tx of [await previewTx(), await addTx(new BN(1))]) {
          let failure: unknown;
          try { await connection.sendTransaction(tx, [payer]); } catch (error) { failure = error; }
          expect(String(failure)).to.include(testCase.error);
          expect(Buffer.from(svm.getAccount(fixture.market)!.data).equals(before)).to.equal(true);
        }
        continue;
      }
      // Exercise both first and subsequent deposits. A submitted preview
      // must not persist its hypothetical reserves, shares, or curve state.
      for (let deposit = 0; deposit < 2; deposit++) {
        svm.expireBlockhash();
        const before = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
        const lpBefore = await getAccount(connection as any, owner.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID);
        const preview = decodePreviewAddLiquidityReturnData(await simulateReturnData(await previewTx())) as any;
        await connection.sendTransaction(await previewTx(), [payer]);
        const afterPreview = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
        expect(afterPreview.base_side.reserves.cash_reserve.eq(before.base_side.reserves.cash_reserve)).to.equal(true);
        expect(afterPreview.quote_side.reserves.cash_reserve.eq(before.quote_side.reserves.cash_reserve)).to.equal(true);
        expect(afterPreview.base_side.shares.srlp_supply.eq(before.base_side.shares.srlp_supply)).to.equal(true);
        expect(afterPreview.initial_liquidity_authority.equals(before.initial_liquidity_authority)).to.equal(true);
        expect(afterPreview.amm.initialized).to.equal(before.amm.initialized);
        await connection.sendTransaction(await addTx(preview.srlpAmount), [payer]);
        const after = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
        const lpAfter = await getAccount(connection as any, owner.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID);
        expect(lpAfter.amount - lpBefore.amount).to.equal(BigInt(preview.srlpAmount.toString()));
        expect(after.base_side.reserves.cash_reserve.sub(before.base_side.reserves.cash_reserve).eq(preview.baseReserveCredit)).to.equal(true);
        expect(after.quote_side.reserves.cash_reserve.sub(before.quote_side.reserves.cash_reserve).eq(preview.quoteReserveCredit)).to.equal(true);
        expect(after.amm.initialized).to.equal(true);
        expect(after.risk_revision.eq(after.curve_revision)).to.equal(true);
      }
    }
  });

  it("adds V1-style limiting-side liquidity with Token-2022 transfer-fee assets", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 100, 10_000n);
    const quoteMint = await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n);
    const fixture = await initializeFinalMarketWithMints(61, baseMint, quoteMint);
    const ownerBaseAccount = await createAccount(
      connection as any,
      payer,
      fixture.baseMint,
      payer.publicKey,
      Keypair.generate(),
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const ownerQuoteAccount = await createAccount(
      connection as any,
      payer,
      fixture.quoteMint,
      payer.publicKey,
      Keypair.generate(),
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const ownerSrlpAccount = await createToken2022Ata(fixture.srlpMint, payer.publicKey);
    await mintTo(
      connection as any,
      payer,
      fixture.baseMint,
      ownerBaseAccount,
      payer,
      1_000_000,
      [],
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    await mintTo(
      connection as any,
      payer,
      fixture.quoteMint,
      ownerQuoteAccount,
      payer,
      1_000_000,
      [],
      undefined,
      TOKEN_2022_PROGRAM_ID
    );

    const previewAddLiquidity = async (baseDepositAmount: number, quoteDepositAmount: number) =>
      decodePreviewAddLiquidityReturnData(
        await simulateReturnData(
          await program.methods
            .previewAddLiquidity({
              baseDepositAmount: new BN(baseDepositAmount),
              quoteDepositAmount: new BN(quoteDepositAmount),
            })
            .accounts({
              market: fixture.market,
              baseMint: fixture.baseMint,
              quoteMint: fixture.quoteMint,
            })
            .transaction()
        )
      ) as any;

    const sendAddLiquidity = async (
      baseDepositAmount: number,
      quoteDepositAmount: number,
      minSrlpAmount: anchor.BN | number
    ) => {
      const tx = await program.methods
        .addLiquidity({
          baseDepositAmount: new BN(baseDepositAmount),
          quoteDepositAmount: new BN(quoteDepositAmount),
          minSrlpAmount: BN.isBN(minSrlpAmount) ? minSrlpAmount : new BN(minSrlpAmount),
        })
        .accounts({
          market: fixture.market,
          futarchyAuthority,
          owner: payer.publicKey,
          baseMint: fixture.baseMint,
          quoteMint: fixture.quoteMint,
          srlpMint: fixture.srlpMint,
          baseReserveVault: fixture.baseReserveVault,
          quoteReserveVault: fixture.quoteReserveVault,
          ownerBaseAccount,
          ownerQuoteAccount,
          ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.baseMint,
            "srlp"
          )[0],
        quoteYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.quoteMint,
            "srlp"
          )[0],
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          systemProgram: SystemProgram.programId,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction();
      await connection.sendTransaction(tx, [payer]);
    };

    const firstPreview = await previewAddLiquidity(101_000, 202_000);
    expect(firstPreview.baseTransferFee.toNumber()).to.be.greaterThan(0);
    expect(firstPreview.quoteTransferFee.toNumber()).to.be.greaterThan(0);

    await sendAddLiquidity(101_000, 202_000, 1);
    trackV2Instruction("addLiquidity", this.test?.title);

    let marketAccount = svm.getAccount(fixture.market);
    expect(marketAccount).to.not.equal(null);
    let decoded = accountCoder.decode("Market", Buffer.from(marketAccount!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(
      firstPreview.baseReserveCredit.toNumber()
    );
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.equal(
      firstPreview.quoteReserveCredit.toNumber()
    );

    const baseOwnerBefore = await getAccount(
      connection as any,
      ownerBaseAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const quoteOwnerBefore = await getAccount(
      connection as any,
      ownerQuoteAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const secondPreview = await previewAddLiquidity(10_000, 50_000);
    trackV2Instruction("previewAddLiquidity", this.test?.title);

    expect(secondPreview.baseTransferFee.toNumber()).to.be.greaterThan(0);
    expect(secondPreview.quoteTransferFee.toNumber()).to.be.greaterThan(0);
    expect(secondPreview.unusedQuoteAmount.toNumber()).to.be.greaterThan(0);

    await sendAddLiquidity(10_000, 50_000, secondPreview.srlpAmount);
    trackV2Instruction("addLiquidity", this.test?.title);

    const baseOwnerAfter = await getAccount(
      connection as any,
      ownerBaseAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const quoteOwnerAfter = await getAccount(
      connection as any,
      ownerQuoteAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(baseOwnerBefore.amount - baseOwnerAfter.amount).to.equal(
      BigInt(secondPreview.baseTransferAmount.toNumber())
    );
    expect(quoteOwnerBefore.amount - quoteOwnerAfter.amount).to.equal(
      BigInt(secondPreview.quoteTransferAmount.toNumber())
    );

    marketAccount = svm.getAccount(fixture.market);
    expect(marketAccount).to.not.equal(null);
    decoded = accountCoder.decode("Market", Buffer.from(marketAccount!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(
      firstPreview.baseReserveCredit
        .add(secondPreview.baseReserveCredit)
        .toNumber()
    );
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.equal(
      firstPreview.quoteReserveCredit
        .add(secondPreview.quoteReserveCredit)
        .toNumber()
    );
    expect(decoded.base_side.shares.srlp_supply.toNumber()).to.equal(
      secondPreview.srlpSupply.toNumber()
    );
    expect(decoded.quote_side.shares.srlp_supply.toNumber()).to.equal(
      secondPreview.srlpSupply.toNumber()
    );

    const swapPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(10_000) })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    );
    trackV2Instruction("previewSwap", this.test?.title);
    expect(swapPreview.transferFee.toNumber()).to.equal(100);
    expect(swapPreview.reserveCredit.toNumber()).to.equal(9_900);
    const previewVaultDebit = BigInt(swapPreview.amountOut.toString());
    const previewOutputFee = (previewVaultDebit * 50n + 9_999n) / 10_000n;
    expect(BigInt(swapPreview.outputTransferFee.toString())).to.equal(previewOutputFee);
    expect(BigInt(swapPreview.netAmountOut.toString())).to.equal(previewVaultDebit - previewOutputFee);

    const token2022SwapMeasurement = await swapBaseForQuote(
      {
        ...fixture,
        ownerBaseAccount,
        ownerQuoteAccount,
        ownerSrlpAccount,
      },
      [],
      10_000,
      1
    );
    recordSwapComputeScenario("token_2022_swap", token2022SwapMeasurement);
    const executed = cpiEvent(token2022SwapMeasurement.transaction, "swapExecuted");
    await expectSwapMarketState(executed, fixture.market);
    // The input transfer fee is excluded from AMM volume, while the output
    // transfer fee does not reduce the pool's executed output.
    expect(executed.amountIn.toString()).to.equal("9900");
    expect(executed.amountInAfterFee.lt(executed.amountIn)).to.equal(true);
    const quoteOwnerAfterSwap = await getAccount(
      connection as any, ownerQuoteAccount, undefined, TOKEN_2022_PROGRAM_ID
    );
    const poolOutput = BigInt(executed.amountOut.toString());
    const outputTransferFee = (poolOutput * 50n + 9_999n) / 10_000n;
    expect(outputTransferFee > 0n && outputTransferFee < 10_000n).to.equal(true);
    expect(poolOutput).to.equal(previewVaultDebit);
    expect(quoteOwnerAfterSwap.amount - quoteOwnerAfter.amount).to.equal(poolOutput - outputTransferFee);
    expect(quoteOwnerAfterSwap.amount - quoteOwnerAfter.amount).to.equal(
      BigInt(swapPreview.netAmountOut.toString())
    );
  });

  it("accrues and claims permissioned referral interest for Token-2022 assets", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 100, 10_000n, true);
    const quoteMint = await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n, true);
    const fixture = await initializeFinalMarketWithMints(71, baseMint, quoteMint);
    const ownerBaseAccount = await createAccount(
      connection as any,
      payer,
      fixture.baseMint,
      payer.publicKey,
      Keypair.generate(),
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const ownerQuoteAccount = await createAccount(
      connection as any,
      payer,
      fixture.quoteMint,
      payer.publicKey,
      Keypair.generate(),
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const ownerSrlpAccount = await createToken2022Ata(fixture.srlpMint, payer.publicKey);
    await mintTo(
      connection as any,
      payer,
      fixture.baseMint,
      ownerBaseAccount,
      payer,
      1_000_000,
      [],
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    await mintTo(
      connection as any,
      payer,
      fixture.quoteMint,
      ownerQuoteAccount,
      payer,
      1_000_000,
      [],
      undefined,
      TOKEN_2022_PROGRAM_ID
    );

    const addLiquidityTx = await program.methods
      .addLiquidity({
        baseDepositAmount: new BN(101_000),
        quoteDepositAmount: new BN(202_000),
        minSrlpAmount: new BN(1),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerBaseAccount,
        ownerQuoteAccount,
        ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.baseMint,
          "srlp"
        )[0],
        quoteYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.quoteMint,
          "srlp"
        )[0],
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(addLiquidityTx, [payer]);
    standOutflowBalances(fixture.market);

    await updateInterestRevenue(10_000, 5_000);
    const referralPartner = await configureReferralPartner(payer.publicKey, 7_500);
    const referralAccrual = await initializeReferralAccrual(
      payer.publicKey,
      fixture.market,
      fixture.quoteMint
    );
    trackV2Instruction("configureReferralPartner", this.test?.title);
    trackV2Instruction("initializeReferralAccrual", this.test?.title);

    const borrowPositionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, borrowPositionId)[0];
    const depositTx = await program.methods
      .depositCollateral({
        positionId: borrowPositionId,
        depositAmount: new BN(20_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: ownerBaseAccount,
        borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(depositTx, [payer]);

    const preview = decodePreviewBorrowCapacityReturnData(
      await simulateReturnData(
        await program.methods
          .previewBorrowCapacity({
            collateralAmount: new BN(19_800),
            projectedBorrowAmount: new BN(10_000),
          })
          .accounts({
            market: fixture.market,
            collateralAssetMint: fixture.baseMint,
            debtAssetMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    expect(preview.projectedDebtAmount.toNumber()).to.equal(10_000);

    const ownerQuoteBefore = await getAccount(
      connection as any,
      ownerQuoteAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const borrowTx = await program.methods
      .borrow({
        borrowAmount: new BN(10_000),
        minDebtAmountOut: new BN(9_950),
        minLiquidationCfBps: 8_500,
        referrer: payer.publicKey,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: ownerQuoteAccount,
        borrowPosition,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(borrowTx, [payer]);
    trackV2Instruction("borrow", this.test?.title);
    expectDebtUpdated(borrowTx, borrowPosition);

    const ownerQuoteAfter = await getAccount(
      connection as any,
      ownerQuoteAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(ownerQuoteAfter.amount - ownerQuoteBefore.amount).to.equal(9_950n);
    let position = accountCoder.decode(
      "BorrowPosition",
      Buffer.from(svm.getAccount(borrowPosition)!.data)
    ) as any;
    expect(position.fixed_quote_shares.toNumber()).to.equal(10_000);
    expect(position.quote_referral_partner.toString()).to.equal(referralPartner.toString());
    expect(position.quote_referral_interest_share_bps).to.equal(5_000);
    let accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    expect(accrual.amount.toNumber()).to.equal(0);

    await configureReferralPartner(payer.publicKey, 1_000, false);
    advanceClockByYear();

    const repayTx = await program.methods
      .repay({ repayAmount: new BN(5_000) })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: ownerQuoteAccount,
        borrowPosition,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(repayTx, [payer]);
    trackV2Instruction("repay", this.test?.title);
    expectDebtUpdated(repayTx, borrowPosition);

    accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    const claimable = BigInt(accrual.amount.toString());
    expect(claimable > 0n).to.equal(true);
    const market = accountCoder.decode(
      "Market",
      Buffer.from(svm.getAccount(fixture.market)!.data)
    ) as any;
    expect(BigInt(market.quote_side.fees.referral_interest_liability.toString())).to.equal(
      claimable
    );
    // Referral revenue is protocol interest booked in the reserve vault,
    // outside reserve cash.
    const reserveVaultBefore = await getAccount(
      connection as any,
      fixture.quoteReserveVault,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(reserveVaultBefore.amount >= claimable).to.equal(true);

    const recipientTokenAccount = await createAccount(
      connection as any,
      payer,
      fixture.quoteMint,
      payer.publicKey,
      Keypair.generate(),
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const claimTx = () => program.methods
      .claimReferralInterest()
      .accounts({
        market: fixture.market,
        authority: payer.publicKey,
        referralPartner,
        assetMint: fixture.quoteMint,
        referralAccrual,
        reserveVault: fixture.quoteReserveVault,
        recipientTokenAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    // With breaker room for only half of it, the claim pays that half and
    // the rest stays accrued until the room refills.
    expect(claimable > 1n).to.equal(true);
    const part = claimable / 2n;
    squeezeOutflowRoom(fixture.market, 1, part);
    await connection.sendTransaction(await claimTx(), [payer]);
    trackV2Instruction("claimReferralInterest", this.test?.title);
    accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    expect(BigInt(accrual.amount.toString())).to.equal(claimable - part);
    standOutflowBalances(fixture.market);
    svm.expireBlockhash();
    await connection.sendTransaction(await claimTx(), [payer]);

    accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    expect(accrual.amount.toNumber()).to.equal(0);
    const recipient = await getAccount(
      connection as any,
      recipientTokenAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(recipient.amount > 0n && recipient.amount <= claimable).to.equal(true);
  });

  it("rejects externally hooked Token-2022 asset mints even with scaled UI amounts", async function () {
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const quoteMint = await createDeferredHookMint(payer.publicKey, 6, true);
    await connection.sendTransaction(new Transaction().add(createUpdateTransferHookInstruction(
      quoteMint, payer.publicKey, REFERRAL_TRANSFER_HOOK_PROGRAM_ID, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    const paramsHash = await creationParamsHash();
    const [market] = deriveMarketAddress(baseMint, quoteMint, paramsHash);

    let rejection: unknown;
    try {
      await initializeFinalMarketWithMints(72, baseMint, quoteMint);
    } catch (error) {
      rejection = error;
    }

    expect(rejection).to.not.equal(undefined);
    expect(String(rejection)).to.include("InvalidTokenProgram");
    expect(svm.getAccount(market)).to.equal(null);
  });

  for (const assetProgram of [TOKEN_PROGRAM_ID, TOKEN_2022_PROGRAM_ID]) {
    it(`supports issuer-freezable assets while enforcing frozen-vault transfers (${assetProgram.equals(TOKEN_PROGRAM_ID) ? "legacy" : "Token-2022"})`, async function () {
      const baseMint = await createMint(
        connection as any, payer, payer.publicKey, payer.publicKey, 6,
        undefined, undefined, assetProgram
      );
      const quoteMint = await createMint(
        connection as any, payer, payer.publicKey, payer.publicKey, 6,
        undefined, undefined, assetProgram
      );
      const paramsSeed = assetProgram.equals(TOKEN_PROGRAM_ID) ? 73 : 74;
      const fixture = await addBalancedLiquidity(
        paramsSeed, marketConfig(), undefined, 6, assetProgram,
        { base: baseMint, quote: quoteMint }
      );
      expect(svm.getAccount(fixture.market)).to.not.equal(null);
      for (const lpMint of [fixture.srlpMint, fixture.baseHlpMint, fixture.quoteHlpMint]) {
        expect((await getMint(connection as any, lpMint, undefined, TOKEN_2022_PROGRAM_ID)).freezeAuthority).to.equal(null);
      }
      let swapAmount = 100;
      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), swapAmount++, 1);

      // Admission does not defeat issuer freezes. Failed custody transfers
      // must revert Dusk's ledger and token movements, for either vault.
      for (const [vault, mint] of [
        [fixture.baseReserveVault, baseMint],
        [fixture.quoteReserveVault, quoteMint],
      ]) {
        await freezeAccount(connection as any, payer, vault, mint, payer, [], undefined, assetProgram);
        const accounts = [fixture.market, fixture.baseReserveVault, fixture.quoteReserveVault,
          fixture.ownerBaseAccount, fixture.ownerQuoteAccount, fixture.srlpMint];
        const before = accounts.map((key) => Buffer.from(svm.getAccount(key)!.data));
        let rejection: unknown;
        try { await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), swapAmount++, 1); }
        catch (error) { rejection = error; }
        expect(rejection).to.not.equal(undefined);
        expect(String(rejection)).to.match(/frozen/i);
        accounts.forEach((key, index) => expect(Buffer.from(svm.getAccount(key)!.data).equals(before[index])).to.equal(true));
        await thawAccount(connection as any, payer, vault, mint, payer, [], undefined, assetProgram);
        await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), swapAmount++, 1);
      }
    });
  }

  async function createUsdvAssetMint() {
    const captured = JSON.parse(fs.readFileSync(path.join(__dirname, "fixtures/usdv-mint-mainnet.json"), "utf8"));
    const quoteMint = Keypair.generate().publicKey;
    const data = Buffer.from(captured.account.data[0], "base64");
    // Rebind authorities and clear supply inside this local-only token fixture.
    data.writeUInt32LE(1, 0); payer.publicKey.toBuffer().copy(data, 4);
    data.writeBigUInt64LE(0n, 36);
    data.writeUInt32LE(1, 46); payer.publicKey.toBuffer().copy(data, 50);
    for (let offset = 166; offset + 4 <= data.length;) {
      const type = data.readUInt16LE(offset), length = data.readUInt16LE(offset + 2);
      const extension = data.subarray(offset + 4, offset + 4 + length);
      if (type === 14) {
        expect(extension.subarray(0, 32).some(byte => byte !== 0)).to.equal(true);
        expect(extension.subarray(32, 64).every(byte => byte === 0)).to.equal(true);
      }
      if (type === 26) expect(extension[32]).to.equal(0);
      if (type === 6) expect(extension[0]).to.equal(1);
      if ([3, 12, 14, 26].includes(type)) payer.publicKey.toBuffer().copy(extension, 0);
      offset += 4 + length;
    }
    svm.setAccount(quoteMint, { lamports: 10_000_000, owner: TOKEN_2022_PROGRAM_ID, executable: false, data });
    return quoteMint;
  }

  it("bootstraps and trades the public USDv extension layout, retaining issuer pause and delegate powers", async function () {
    const quoteMint = await createUsdvAssetMint();
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID);
    const fixture = await addBalancedLiquidity(75, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID, { base: baseMint, quote: quoteMint });
    await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100, 1);
    const guarded = [fixture.market, fixture.baseReserveVault, fixture.quoteReserveVault, fixture.ownerBaseAccount, fixture.ownerQuoteAccount];
    const before = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
    await connection.sendTransaction(new Transaction().add(createPauseInstruction(quoteMint, payer.publicKey)), [payer]);
    let rejection: unknown;
    try { await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 101, 1); } catch (error) { rejection = error; }
    expect(rejection).to.not.equal(undefined);
    expect(String(rejection)).to.match(/paused/i);
    guarded.forEach((key, index) => expect(Buffer.from(svm.getAccount(key)!.data).equals(before[index])).to.equal(true));
    await connection.sendTransaction(new Transaction().add(createResumeInstruction(quoteMint, payer.publicKey)), [payer]);
    await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 102, 1);
    // An admitted permanent delegate retains its SPL-enforced issuer power.
    const ledger = Buffer.from(svm.getAccount(fixture.market)!.data);
    const custody = await getAccount(connection as any, fixture.quoteReserveVault, undefined, TOKEN_2022_PROGRAM_ID);
    await connection.sendTransaction(new Transaction().add(createBurnCheckedInstruction(fixture.quoteReserveVault, quoteMint, payer.publicKey, 1n, 6, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    expect((await getAccount(connection as any, fixture.quoteReserveVault, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(custody.amount - 1n);
    expect(Buffer.from(svm.getAccount(fixture.market)!.data).equals(ledger)).to.equal(true);
    const afterIssuerBurn = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
    let custodyFailure: unknown;
    try { await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 103, 1); } catch (error) { custodyFailure = error; }
    expect(String(custodyFailure)).to.include("UnbackedFeeLiability");
    guarded.forEach((key, index) => expect(Buffer.from(svm.getAccount(key)!.data).equals(afterIssuerBurn[index])).to.equal(true));
    await mintTo(connection as any, payer, quoteMint, fixture.quoteReserveVault, payer, 1n, [], undefined, TOKEN_2022_PROGRAM_ID);
    await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 104, 1);
    await connection.sendTransaction(new Transaction().add(createUpdateTransferHookInstruction(
      quoteMint, payer.publicKey, REFERRAL_TRANSFER_HOOK_PROGRAM_ID, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    let activatedHookFailure: unknown;
    try { await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 105, 1); } catch (error) { activatedHookFailure = error; }
    expect(String(activatedHookFailure)).to.include("InvalidTokenProgram");
  });

  for (const usdvRole of ["collateral", "debt"] as const) {
    it(`borrows, repays and exits with public USDv as ${usdvRole}, preserving issuer freeze and pause semantics`, async function () {
      const usdv = await createUsdvAssetMint();
      const plain = await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID);
      const f = await addBalancedLiquidity(76, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
        usdvRole === "collateral" ? { base: usdv, quote: plain } : { base: plain, quote: usdv });
      const { borrowPosition } = await protectionBorrow(f);
      const repay = () => program.methods.repay({ repayAmount: new BN(10_000) }).accounts({
        market: f.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: f.quoteMint, collateralAssetMint: f.baseMint,
        reserveVault: f.quoteReserveVault, ownerDebtAccount: f.ownerQuoteAccount,
        borrowPosition, referralPartner: null, referralAccrual: null, tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction();
      const withdraw = (amount: number) => program.methods.withdrawCollateral({
        withdrawAmount: new BN(amount), minAssetAmountOut: new BN(amount), minLiquidationCfBps: 0,
      }).accounts({ market: f.market, futarchyAuthority, owner: payer.publicKey, assetMint: f.baseMint,
        collateralVault: f.baseCollateralVault, ownerAssetAccount: f.ownerBaseAccount, borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).transaction();
      const action = async () => connection.sendTransaction(usdvRole === "debt" ? await repay() : await withdraw(1), [payer]);
      const guarded = [f.market, borrowPosition, f.baseCollateralVault, f.quoteReserveVault, f.ownerBaseAccount, f.ownerQuoteAccount];
      const unchangedAfterRejection = async () => {
        svm.expireBlockhash();
        const before = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
        let rejected: unknown;
        try { await action(); } catch (error) { rejected = error; }
        expect(rejected).to.not.equal(undefined);
        guarded.forEach((key, index) => expect(Buffer.from(svm.getAccount(key)!.data).equals(before[index])).to.equal(true));
      };
      const issuerControlledVault = usdvRole === "debt" ? f.quoteReserveVault : f.baseCollateralVault;
      await freezeAccount(connection as any, payer, issuerControlledVault, usdv, payer, [], undefined, TOKEN_2022_PROGRAM_ID);
      await unchangedAfterRejection();
      await thawAccount(connection as any, payer, issuerControlledVault, usdv, payer, [], undefined, TOKEN_2022_PROGRAM_ID);
      await connection.sendTransaction(new Transaction().add(createPauseInstruction(usdv, payer.publicKey)), [payer]);
      await unchangedAfterRejection();
      await connection.sendTransaction(new Transaction().add(createResumeInstruction(usdv, payer.publicKey)), [payer]);
      svm.expireBlockhash();
      await connection.sendTransaction(await repay(), [payer]);
      await connection.sendTransaction(await withdraw(10_000), [payer]);
      expect(svm.getAccount(borrowPosition)).to.equal(null);
      // LP principal uses the same public Token-2022 transfer path on exit.
      const before = (await getAccount(connection as any, usdvRole === "debt" ? f.ownerQuoteAccount : f.ownerBaseAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
      await connection.sendTransaction(await program.methods.removeLiquidity({ srlpAmount: new BN(1_000), minBaseAmountOut: new BN(0), minQuoteAmountOut: new BN(0) }).accounts({
        market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
        baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, ownerBaseAccount: f.ownerBaseAccount,
        ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
        quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction(), [payer]);
      expect((await getAccount(connection as any, usdvRole === "debt" ? f.ownerQuoteAccount : f.ownerBaseAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount > before).to.equal(true);
    });

    it(`flash liquidates public USDv ${usdvRole} and rolls back while its issuer pauses transfers`, async function () {
      const usdv = await createUsdvAssetMint();
      const plain = await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID);
      const f = await addBalancedLiquidity(77, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
        usdvRole === "collateral" ? { base: usdv, quote: plain } : { base: plain, quote: usdv });
      const { borrowPosition } = await protectionBorrow(f, 10_000, 14_500);
      const session = PublicKey.findProgramAddressSync([Buffer.from("liquidation-session"), borrowPosition.toBuffer()], DUSK_PROGRAM_ID)[0];
      const vault = PublicKey.findProgramAddressSync([Buffer.from("liquidation-payment"), borrowPosition.toBuffer(), f.quoteMint.toBuffer()], DUSK_PROGRAM_ID)[0];
      const prefundLamports = await connection.getMinimumBalanceForRentExemption(0);
      if (usdvRole === "debt") await connection.sendTransaction(new Transaction().add(SystemProgram.transfer({fromPubkey: payer.publicKey, toPubkey: vault, lamports: prefundLamports})), [payer]);
      await swapBaseForQuote(f, hlpSwapAccounts(f), 10_000, 1);
      const clock = svm.getClock(); clock.slot += 10_000n; clock.unixTimestamp += 1_000n; svm.setClock(clock);
      await connection.sendTransaction(new Transaction().add(createPauseInstruction(usdv, payer.publicKey)), [payer]);
      const guarded = [f.market, borrowPosition, f.baseCollateralVault, f.quoteReserveVault, f.ownerBaseAccount, f.ownerQuoteAccount];
      const before = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
      let rejected: unknown;
      try { await executeFlash(f, borrowPosition, false, f.baseCollateralVault, 1_000); } catch (error) { rejected = error; }
      expect(rejected).to.not.equal(undefined);
      guarded.forEach((key, index) => expect(Buffer.from(svm.getAccount(key)!.data).equals(before[index])).to.equal(true));
      expect(svm.getAccount(session)).to.equal(null);
      if (usdvRole === "debt") {
        expect(svm.getAccount(vault)!.owner.equals(SystemProgram.programId)).to.equal(true);
        expect(svm.getAccount(vault)!.data.length).to.equal(0);
        expect(svm.getAccount(vault)!.lamports).to.equal(prefundLamports);
      } else expect(svm.getAccount(vault)).to.equal(null);
      await connection.sendTransaction(new Transaction().add(createResumeInstruction(usdv, payer.publicKey)), [payer]);
      svm.expireBlockhash();
      const { tx, event } = await executeFlash(f, borrowPosition, false, f.baseCollateralVault, 1_000);
      expect(event.debtRepaid.toNumber()).to.be.within(999, 1_000);
      expect(event.remainingDebt.gt(new BN(0))).to.equal(true);
      // A USDv debt vault has issuer-controlled default state. An ordinary debt mint closes.
      expect(svm.getAccount(session)).to.equal(null);
      if (usdvRole === "debt") {
        expect((await getAccount(connection as any, vault, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
      } else {
        expectRepaymentVaultClosed(vault, tx, TOKEN_2022_PROGRAM_ID);
      }
      svm.expireBlockhash();
      const reused = await executeFlash(f, borrowPosition, false, f.baseCollateralVault, 1_000);
      expect(reused.event.remainingDebt.lt(event.remainingDebt)).to.equal(true);
    });
  }

  it("honors USDv default-frozen account changes and permits public transfers only after issuer thaw", async function () {
    const usdv = await createUsdvAssetMint();
    await connection.sendTransaction(new Transaction().add(createUpdateDefaultAccountStateInstruction(
      usdv, AccountState.Frozen, payer.publicKey, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    const account = await createAccount(connection as any, payer, usdv, payer.publicKey, undefined, undefined, TOKEN_2022_PROGRAM_ID);
    expect((await getAccount(connection as any, account, undefined, TOKEN_2022_PROGRAM_ID)).isFrozen).to.equal(true);
    let rejected: unknown;
    try { await mintTo(connection as any, payer, usdv, account, payer, 10n, [], undefined, TOKEN_2022_PROGRAM_ID); } catch (error) { rejected = error; }
    expect(rejected).to.not.equal(undefined);
    expect((await getAccount(connection as any, account, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
    await thawAccount(connection as any, payer, account, usdv, payer, [], undefined, TOKEN_2022_PROGRAM_ID);
    svm.expireBlockhash();
    await mintTo(connection as any, payer, usdv, account, payer, 10n, [], undefined, TOKEN_2022_PROGRAM_ID);
    expect((await getAccount(connection as any, account, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(10n);
  });

  it("settles an hLP flash with public USDv assets and an extension-aware payment vault", async function () {
    const f = await addBalancedLiquidity(78, marketConfig(), {
      baseDeposit: 1_000_000_000_000n, quoteDeposit: 1_000_000_000_000n, minSrlp: 1n,
      baseMint: 3_000_000_000_000n, quoteMint: 3_000_000_000_000n,
    }, 6, TOKEN_2022_PROGRAM_ID, {base: await createUsdvAssetMint(), quote: await createUsdvAssetMint()});
    await openBaseHedge(f, 20_000_000_000);
    await openQuoteHedge(f, 20_000_000_000);
    const account = svm.getAccount(f.market)!;
    const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
    market.debt.quote_borrow_index_nad = new BN((BigInt(market.debt.quote_borrow_index_nad.toString()) * 101n / 100n).toString());
    const body = Buffer.alloc(account.data.length - 8);
    const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
    svm.setAccount(f.market, {...account, data: new Uint8Array(Buffer.concat([(accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length)]))});
    const sdk = new DuskHlpLiquidations(createDuskProgram({provider: program.provider}) as any, payer.publicKey);
    const built = await sdk.buildFlash({market: f.market, targetAsset: "base", buyer: payer.publicKey,
      maxSocializedLoss: 0n, route: (context: any) => [createTransferCheckedInstruction(f.ownerQuoteAccount,
        context.debtMint, context.repaymentVault, payer.publicKey, context.requiredPaymentCredit, 6, [], TOKEN_2022_PROGRAM_ID)]});
    await connection.sendTransaction(new Transaction().add(SystemProgram.transfer({fromPubkey: payer.publicKey, toPubkey: built.repaymentVault, lamports: await connection.getMinimumBalanceForRentExemption(0)})), [payer]);
    const stub = new TransactionInstruction({programId: DUSK_PROGRAM_ID, data: Buffer.alloc(0),
      keys: built.instructions.flatMap(ix => [...ix.keys, {pubkey: ix.programId, isWritable: false, isSigner: false}])});
    const slotHash = svm.getSlotHashes()[0];
    slotHash.slot = svm.getClock().slot; slotHash.hash = (await connection.getLatestBlockhash()).blockhash;
    svm.setSlotHashes([slotHash]);
    const plan = marketCreationLookupTablePlan({payer: payer.publicKey, recentSlot: Number(slotHash.slot), initializeMarketInstruction: stub});
    await connection.sendTransaction(new Transaction().add(plan.createInstruction), [payer]);
    for (const ix of plan.extendInstructions) await connection.sendTransaction(new Transaction().add(ix), [payer]);
    svm.warpToSlot(svm.getClock().slot + 1n); svm.expireBlockhash();
    const lookup = new AddressLookupTableAccount({key: plan.address, state: AddressLookupTableAccount.deserialize(svm.getAccount(plan.address)!.data)});
    const send = async (instructions: readonly TransactionInstruction[]) => {
      svm.expireBlockhash();
      const transaction = new VersionedTransaction(new TransactionMessage({payerKey: payer.publicKey,
        recentBlockhash: (await connection.getLatestBlockhash()).blockhash, instructions: [...instructions]}).compileToV0Message([lookup]));
      transaction.sign([payer]); expect(transaction.serialize().length).to.be.at.most(1232);
      return connection.sendTransaction(transaction);
    };
    const guarded = [f.market, f.baseReserveVault, f.quoteReserveVault, f.ownerBaseAccount, f.ownerQuoteAccount];
    const prefunded = svm.getAccount(built.repaymentVault)!;
    await connection.sendTransaction(new Transaction().add(createUpdateDefaultAccountStateInstruction(f.quoteMint,
      AccountState.Frozen, payer.publicKey, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    const beforeFrozen = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
    let frozen: unknown;
    try { await send(built.instructions); } catch (error) { frozen = error; }
    expect(String(frozen)).to.include("Account is frozen");
    expect(String(frozen)).to.include("InstructionErrorCustom { code: 17 }");
    guarded.forEach((key, i) => expect(Buffer.from(svm.getAccount(key)!.data).equals(beforeFrozen[i])).to.equal(true));
    expect(svm.getAccount(built.session)).to.equal(null);
    expect(svm.getAccount(built.repaymentVault)!.owner.equals(SystemProgram.programId)).to.equal(true);
    expect(svm.getAccount(built.repaymentVault)!.lamports).to.equal(prefunded.lamports);
    expect(svm.getAccount(built.repaymentVault)!.data.length).to.equal(0);
    await connection.sendTransaction(new Transaction().add(createUpdateDefaultAccountStateInstruction(f.quoteMint,
      AccountState.Initialized, payer.publicKey, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    await connection.sendTransaction(new Transaction().add(createPauseInstruction(f.quoteMint, payer.publicKey)), [payer]);
    const beforePause = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
    let paused: unknown;
    try { await send(built.instructions); } catch (error) { paused = error; }
    expect(paused).to.not.equal(undefined);
    guarded.forEach((key, i) => expect(Buffer.from(svm.getAccount(key)!.data).equals(beforePause[i])).to.equal(true));
    expect(svm.getAccount(built.session)).to.equal(null);
    expect(svm.getAccount(built.repaymentVault)!.owner.equals(SystemProgram.programId)).to.equal(true);
    expect(svm.getAccount(built.repaymentVault)!.lamports).to.equal(prefunded.lamports);
    expect(svm.getAccount(built.repaymentVault)!.data.length).to.equal(0);
    await connection.sendTransaction(new Transaction().add(createResumeInstruction(f.quoteMint, payer.publicKey)), [payer]);
    await send(built.instructions);
    expect(svm.getAccount(built.session)).to.equal(null);
    const vault = await getAccount(connection as any, built.repaymentVault, undefined, TOKEN_2022_PROGRAM_ID);
    expect(vault.mint.equals(f.quoteMint)).to.equal(true);
    expect(vault.owner.equals(built.session)).to.equal(true);
    expect(vault.amount).to.equal(0n);
    // A later issuer default-state change does not freeze this initialized
    // vault. Reuse still excludes tokens donated before the new session.
    await connection.sendTransaction(new Transaction().add(createUpdateDefaultAccountStateInstruction(f.quoteMint,
      AccountState.Frozen, payer.publicKey, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    const laterAccount = svm.getAccount(f.market)!;
    const later = accountCoder.decode("Market", Buffer.from(laterAccount.data)) as any;
    later.debt.quote_borrow_index_nad = new BN((BigInt(later.debt.quote_borrow_index_nad.toString()) * 101n / 100n).toString());
    const laterBody = Buffer.alloc(laterAccount.data.length - 8);
    const laterLength = (accountCoder as any).accountLayouts.get("Market").layout.encode(later, laterBody);
    svm.setAccount(f.market, {...laterAccount, data: new Uint8Array(Buffer.concat([(accountCoder as any).accountDiscriminator("Market"), laterBody.subarray(0, laterLength)]))});
    const reviewed = await sdk.preview({market:f.market,targetAsset:"base"});
    const donation = BigInt(reviewed.payment.toString());
    expect(donation > 0n).to.equal(true);
    await connection.sendTransaction(new Transaction().add(createTransferCheckedInstruction(f.ownerQuoteAccount,
      f.quoteMint, built.repaymentVault, payer.publicKey, donation, 6, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    const unpaid = await sdk.buildFlash({market:f.market,targetAsset:"base",buyer:payer.publicKey,quote:reviewed,
      maxSocializedLoss:0n,route:()=>[]});
    const beforeUnpaid = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
    let underpayment: unknown;
    try { await send(unpaid.instructions); } catch (error) { underpayment = error; }
    expect(String(underpayment)).to.include("InsufficientAmount");
    guarded.forEach((key, i) => expect(Buffer.from(svm.getAccount(key)!.data).equals(beforeUnpaid[i])).to.equal(true));
    expect((await getAccount(connection as any,built.repaymentVault,undefined,TOKEN_2022_PROGRAM_ID)).amount).to.equal(donation);
    expect(svm.getAccount(built.session)).to.equal(null);
    const next = await sdk.buildFlash({market:f.market,targetAsset:"base",buyer:payer.publicKey,quote:reviewed,
      maxSocializedLoss:0n,route:(context:any)=>[createTransferCheckedInstruction(f.ownerQuoteAccount,
        context.debtMint,context.repaymentVault,payer.publicKey,context.requiredPaymentCredit,6,[],TOKEN_2022_PROGRAM_ID)]});
    await send(next.instructions);
    expect(svm.getAccount(next.session)).to.equal(null);
    expect((await getAccount(connection as any,next.repaymentVault,undefined,TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
  });

  it("rolls back first-use USDv liquidation after a default-frozen flip while an existing vault remains usable", async function () {
    const usdv = await createUsdvAssetMint();
    const base = await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID);
    const f = await addBalancedLiquidity(79, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID, {base, quote: usdv});
    const first = await protectionBorrow(f, 10_000, 14_500);
    const fresh = await protectionBorrow(f, 10_000, 14_500);
    await swapBaseForQuote(f, hlpSwapAccounts(f), 10_000, 1);
    const clock = svm.getClock(); clock.slot += 10_000n; clock.unixTimestamp += 1_000n; svm.setClock(clock);
    await executeFlash(f, first.borrowPosition, false, f.baseCollateralVault, 1_000);
    await connection.sendTransaction(new Transaction().add(createUpdateDefaultAccountStateInstruction(usdv,
      AccountState.Frozen, payer.publicKey, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    const session = PublicKey.findProgramAddressSync([Buffer.from("liquidation-session"), fresh.borrowPosition.toBuffer()], DUSK_PROGRAM_ID)[0];
    const vault = PublicKey.findProgramAddressSync([Buffer.from("liquidation-payment"), fresh.borrowPosition.toBuffer(), usdv.toBuffer()], DUSK_PROGRAM_ID)[0];
    const guarded = [f.market, fresh.borrowPosition, f.baseCollateralVault, f.quoteReserveVault, f.ownerBaseAccount, f.ownerQuoteAccount];
    const before = guarded.map(key => Buffer.from(svm.getAccount(key)!.data));
    let rejected: unknown;
    try { await executeFlash(f, fresh.borrowPosition, false, f.baseCollateralVault, 1_000); } catch (error) { rejected = error; }
    expect(rejected).to.not.equal(undefined);
    guarded.forEach((key, i) => expect(Buffer.from(svm.getAccount(key)!.data).equals(before[i])).to.equal(true));
    expect(svm.getAccount(session)).to.equal(null);
    expect(svm.getAccount(vault)).to.equal(null);
    svm.expireBlockhash();
    const reused = await executeFlash(f, first.borrowPosition, false, f.baseCollateralVault, 1_000);
    expect(reused.event.debtRepaid.toNumber()).to.be.within(999, 1_000);
  });

  it("supports the hLP launch profile for base hLP entry", async function () {
    const fixture = await addBalancedLiquidity(44);
    const ownerBaseBefore = await getAccount(connection as any, fixture.ownerBaseAccount);
    const hedge = await openBaseHedge(fixture);
    trackV2Instruction("depositSingleSided", this.test?.title);

    const ownerBaseAfter = await getAccount(connection as any, fixture.ownerBaseAccount);
    expect(ownerBaseAfter.amount).to.equal(ownerBaseBefore.amount - 10_000n);

    const ownerHlp = await getAccount(
      connection as any,
      hedge.ownerBaseHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const vaultSrlp = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(ownerHlp.amount).to.equal(10_000n);
    // No other vault is live, so the whole deposit buys srLP.
    expect(vaultSrlp.amount).to.equal(14_141n);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(110_000);
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.equal(219_998);
    expect(decoded.base_hlp_vault.srlp_shares.toNumber()).to.equal(14_141);
    expect(decoded.base_side.fees.swap_fee_custody_balance.toNumber()).to.equal(0);
    expect(decoded.base_hlp_vault.hlp_supply.toNumber()).to.equal(10_000);
    expect(decoded.base_hlp_vault.debt_shares.toNumber()).to.be.greaterThan(0);
  });

  it("previews hLP funding admission without mutating market or mints", async function () {
    const fixture = await addBalancedLiquidity(121);
    const before = Buffer.from(svm.getAccount(fixture.market)!.data);
    for (const [targetHlpMint, side] of [[fixture.baseHlpMint, "base"], [fixture.quoteHlpMint, "quote"]] as const) {
      const tx = await program.methods.previewHlpDepositCapacity().accountsStrict({
        market: fixture.market,
        futarchyAuthority,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        targetHlpMint,
        oppositeHlpMint: side === "base" ? fixture.quoteHlpMint : fixture.baseHlpMint,
      }).transaction();
      expect(tx.instructions.every((ix: any) => ix.keys.every((meta: any) => !meta.isWritable))).to.equal(true);
      const preview = decodePreviewHlpDepositCapacityReturnData(await simulateReturnData(tx));
      expect(preview.market.equals(fixture.market)).to.equal(true);
      expect(preview.hlpMint.equals(targetHlpMint)).to.equal(true);
      expect(preview.targetAsset).to.have.property(side);
      expect(preview.status).to.have.property("ready");
      expect(preview.fundingLimitGross.toString()).to.equal(preview.fundingLimitNet.toString());
      expect(preview.fundingLimitNet.toNumber()).to.be.greaterThan(0);
      // Neither side has a cohort yet, so each quotes a first deposit that borrows.
      expect(preview.minFirstDepositGross.toString()).to.equal(preview.minFirstDepositNet.toString());
      expect(preview.minFirstDepositNet.toNumber()).to.be.greaterThan(0);
      expect(preview.minFirstDepositNet.lte(preview.fundingLimitNet)).to.equal(true);
      await connection.sendTransaction(tx, [payer]);
      expect(Buffer.from(svm.getAccount(fixture.market)!.data).equals(before)).to.equal(true);
    }
    trackV2Instruction("previewHlpDepositCapacity", this.test?.title);
  });

  it("previews hLP order trigger metrics", async function () {
    const fixture = await addBalancedLiquidity(122);
    await openBaseHedge(fixture, 10_000);

    const preview = decodePreviewHlpOrderTriggerReturnData(
      await simulateReturnData(
        await program.methods
          .previewHlpOrderTrigger({
            targetAsset: 0,
            hlpAmount: new BN(1_000),
          })
          .accounts({
            market: fixture.market,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewHlpOrderTrigger", this.test?.title);

    expect(preview.principalNavPerTokenNad.toNumber()).to.be.greaterThan(0);
  });

  for (const feeExtension of [false, true]) {
    it(`checks the hLP order recipient and settlement signature (fee extension: ${feeExtension})`, async function () {
      await checkOrderYieldSettlement.call(this, feeExtension);
    });
  }

  async function checkOrderYieldSettlement(this: Mocha.Context, feeExtension: boolean) {
    const assetProgram = feeExtension ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
    const mints = feeExtension ? {
      base: await createTransferFeeMint(payer.publicKey, 6, 0),
      quote: await createTransferFeeMint(payer.publicKey, 6, 0),
    } : undefined;
    const fixture = await addBalancedLiquidity(123, marketConfig(), undefined, 6, assetProgram, mints);
    const hedge = await openBaseHedge(fixture, 10_000);
    await initializeLpTransferHook(fixture, fixture.baseHlpMint);
    const attacker = Keypair.generate();
    await connection.requestAirdrop(attacker.publicKey, LAMPORTS_PER_SOL);
    const attackerHlpAccount = await createToken2022Ata(
      fixture.baseHlpMint,
      attacker.publicKey
    );
    await initializeYieldAccounts(
      fixture,
      attacker.publicKey,
      fixture.baseHlpMint,
      "hlp"
    );

    const fundAttackerIx = await createTransferCheckedWithTransferHookInstruction(
      connection as any,
      hedge.ownerBaseHlpAccount,
      fixture.baseHlpMint,
      attackerHlpAccount,
      payer.publicKey,
      2n,
      6,
      [],
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    await connection.sendTransaction(new Transaction().add(fundAttackerIx), [payer]);

    const orderId = new BN(7);
    const order = PublicKey.findProgramAddressSync(
      [
        Buffer.from("hlp_order"),
        fixture.market.toBuffer(),
        payer.publicKey.toBuffer(),
        fixture.baseHlpMint.toBuffer(),
        orderId.toArrayLike(Buffer, "le", 8),
      ],
      LEVERAGE_DELEGATE_PROGRAM_ID
    )[0];
    const custodyHlpAccount = await createToken2022Ata(fixture.baseHlpMint, order);
    const orderYield = await initializeYieldAccounts(
      fixture,
      order,
      fixture.baseHlpMint,
      "hlp"
    );
    const createHookAccounts = buildLpTransferHookAccountMetas({
      lpMint: fixture.baseHlpMint,
      market: fixture.market,
      sourceOwner: payer.publicKey,
      destinationOwner: order,
      baseMint: fixture.baseMint,
      quoteMint: fixture.quoteMint,
      tokenKind: "hlp",
    });
    const createOrderTx = await leverageDelegateProgram.methods
      .createHlpOrder({
        orderId,
        kind: 1,
        hlpAmount: new BN(1_000),
        triggerNad: new BN(1),
        minTargetAmountOut: new BN(0),
      })
      .accounts({
        market: fixture.market,
        targetHlpMint: fixture.baseHlpMint,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        order,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        custodyHlpAccount,
        baseYieldAccount: orderYield.baseYieldAccount,
        quoteYieldAccount: orderYield.quoteYieldAccount,
        owner: payer.publicKey,
        duskEventAuthority: eventAuthority(),
        duskProgram: DUSK_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .remainingAccounts(createHookAccounts)
      .transaction();
    await connection.sendTransaction(createOrderTx, [payer]);
    // Delegate -> Token-2022 -> hook -> event self-CPI reaches stack height 4.
    expectLpTransferred(createOrderTx, {
      market: fixture.market,
      lpMint: fixture.baseHlpMint,
      tokenKind: 1,
      sourceOwner: payer.publicKey,
      destinationOwner: order,
      amount: 1_000n,
    });

    const donationIx = await createTransferCheckedWithTransferHookInstruction(
      connection as any,
      attackerHlpAccount,
      fixture.baseHlpMint,
      custodyHlpAccount,
      attacker.publicKey,
      1n,
      6,
      [],
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    await connection.sendTransaction(new Transaction().add(donationIx), [attacker]);
    expect(
      (await getAccount(
        connection as any,
        custodyHlpAccount,
        undefined,
        TOKEN_2022_PROGRAM_ID
      )).amount
    ).to.equal(1_001n);

    // The order PDA owns the LP, so it cannot sign for itself. The user
    // remains the yield recipient and harvests on the PDA's behalf, which is
    // the whole reason the caller and the owner are separate accounts.
    svm.warpToSlot(svm.getClock().slot + 1n); // hLP minted in a slot earns swap fees from the next slot.
    await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
    svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.
    const orderBeforeHarvest = Buffer.from(svm.getAccount(order)!.data);
    const ownerBalanceBeforeHarvest = (await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetProgram)).amount;

    const harvestAccounts = {
      market: fixture.market,
      owner: order,
      assetMint: fixture.baseMint,
      lpMint: fixture.baseHlpMint,
      ownerLpAccount: custodyHlpAccount,
      reserveVault: fixture.baseReserveVault,
      recipientAssetAccount: fixture.ownerBaseAccount,
      yieldAccount: orderYield.baseYieldAccount,
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(),
      program: DUSK_PROGRAM_ID,
    };

    // A stranger has no standing, even though the funds could only ever land
    // in the recipient's own account: the timing is the holder's to choose.
    const strangerTx = await program.methods
      .harvest({ tokenKind: { hlp: {} } })
      .accounts({ ...harvestAccounts, caller: attacker.publicKey })
      .transaction();
    strangerTx.feePayer = attacker.publicKey;
    let strangerRejection: unknown;
    try {
      await connection.sendTransaction(strangerTx, [attacker]);
    } catch (error) {
      strangerRejection = error;
    }
    expect(strangerRejection).to.not.equal(undefined);
    expect((await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetProgram)).amount).to.equal(
      ownerBalanceBeforeHarvest
    );

    const harvestTx = await program.methods
      .harvest({ tokenKind: { hlp: {} } })
      .accounts({
        market: fixture.market,
        owner: order,
        caller: payer.publicKey,
        assetMint: fixture.baseMint,
        lpMint: fixture.baseHlpMint,
        ownerLpAccount: custodyHlpAccount,
        reserveVault: fixture.baseReserveVault,
        recipientAssetAccount: fixture.ownerBaseAccount,
        yieldAccount: orderYield.baseYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    harvestTx.feePayer = payer.publicKey;
    await connection.sendTransaction(harvestTx, [payer]);
    expect(cpiEvent(harvestTx, "yieldClaimed").metadata.signer.equals(payer.publicKey)).to.equal(true);
    expect((await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetProgram)).amount > ownerBalanceBeforeHarvest).to.equal(true);
    expect(Buffer.from(svm.getAccount(order)!.data).equals(orderBeforeHarvest)).to.equal(true);
    expect((await getAccount(connection as any, custodyHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(1_001n);

    // Generate enough shared fees for a whole atom at the order's
    // receipt size after inventory charges and the prior hedge rebuild.
    await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 220_000, 1);
    svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.

    const cancelHookAccounts = buildLpTransferHookAccountMetas({
      lpMint: fixture.baseHlpMint,
      market: fixture.market,
      sourceOwner: order,
      destinationOwner: payer.publicKey,
      baseMint: fixture.baseMint,
      quoteMint: fixture.quoteMint,
      tokenKind: "hlp",
    });
    const cancelTx = await leverageDelegateProgram.methods
      .cancelHlpOrder({ orderId })
      .accounts({
        order,
        targetHlpMint: fixture.baseHlpMint,
        custodyHlpAccount,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        owner: payer.publicKey,
        token2022Program: TOKEN_2022_PROGRAM_ID,
      })
      .remainingAccounts(cancelHookAccounts)
      .transaction();
    const custodyBeforeCancel = (await getAccount(connection as any, custodyHlpAccount, undefined, TOKEN_2022_PROGRAM_ID))
      .amount;
    await connection.sendTransaction(cancelTx, [payer]);
    expectLpTransferred(cancelTx, {
      market: fixture.market,
      lpMint: fixture.baseHlpMint,
      tokenKind: 1,
      sourceOwner: order,
      destinationOwner: payer.publicKey,
      amount: custodyBeforeCancel,
    });

    expect(
      (await getAccount(
        connection as any,
        custodyHlpAccount,
        undefined,
        TOKEN_2022_PROGRAM_ID
      )).amount
    ).to.equal(0n);

    // Mints in the other order are refused, as at creation.
    const swappedSettleTx = await leverageDelegateProgram.methods
      .settleHlpOrderYield({ orderId })
      .accounts({
        order,
        market: fixture.market,
        targetHlpMint: fixture.baseHlpMint,
        custodyHlpAccount,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        baseMint: fixture.quoteMint,
        quoteMint: fixture.baseMint,
        baseReserveVault: fixture.quoteReserveVault,
        quoteReserveVault: fixture.baseReserveVault,
        baseYieldAccount: orderYield.quoteYieldAccount,
        quoteYieldAccount: orderYield.baseYieldAccount,
        ownerBaseAccount: fixture.ownerQuoteAccount,
        ownerQuoteAccount: fixture.ownerBaseAccount,
        owner: payer.publicKey,
        duskEventAuthority: eventAuthority(),
        duskProgram: DUSK_PROGRAM_ID,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
      })
      .transaction();
    swappedSettleTx.feePayer = payer.publicKey;
    const orderBeforeSwapped = Buffer.from(svm.getAccount(order)!.data);
    let swappedRejection: unknown;
    try {
      await connection.sendTransaction(swappedSettleTx, [payer]);
    } catch (error) {
      swappedRejection = error;
    }
    expect(String(swappedRejection)).to.include("InvalidTokenAccount");
    expect(Buffer.from(svm.getAccount(order)!.data).equals(orderBeforeSwapped)).to.equal(true);

    const ownerBalanceBeforeSettle = (await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetProgram)).amount;
    const settleTx = await leverageDelegateProgram.methods
      .settleHlpOrderYield({ orderId })
      .accounts({
        order,
        market: fixture.market,
        targetHlpMint: fixture.baseHlpMint,
        custodyHlpAccount,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        baseYieldAccount: orderYield.baseYieldAccount,
        quoteYieldAccount: orderYield.quoteYieldAccount,
        ownerBaseAccount: fixture.ownerBaseAccount,
        ownerQuoteAccount: fixture.ownerQuoteAccount,
        owner: payer.publicKey,
        duskEventAuthority: eventAuthority(),
        duskProgram: DUSK_PROGRAM_ID,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
      })
      .transaction();
    settleTx.feePayer = attacker.publicKey;
    if (feeExtension) {
      const before = Buffer.from(svm.getAccount(order)!.data);
      let rejection: unknown;
      try {
        await connection.sendTransaction(settleTx, [attacker]);
      } catch (error) {
        rejection = error;
      }
      expect(String(rejection)).to.include("OwnerSignatureRequired");
      expect(Buffer.from(svm.getAccount(order)!.data).equals(before)).to.equal(true);
      settleTx.feePayer = payer.publicKey;
      await connection.sendTransaction(settleTx, [payer]);
    } else {
      await connection.sendTransaction(settleTx, [attacker]);
    }
    trackV2Instruction("settleHlpOrderYield", this.test?.title);

    expect((await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetProgram)).amount > ownerBalanceBeforeSettle).to.equal(true);
    expect(svm.getAccount(order)).to.equal(null);
    expect(svm.getAccount(custodyHlpAccount)).to.equal(null);
  }

  it("SDK hLP builder repairs prefunded System-owned yield and srLP vault PDAs in the action transaction", async function () {
    const fixture = await addBalancedLiquidity(94);
    const ownerHlpAccount = await createToken2022Ata(fixture.baseHlpMint, payer.publicKey);
    const hlpSrlpAccount = deriveHlpSrlpVaultAddress(
      fixture.market,
      fixture.baseHlpMint,
      fixture.srlpMint
    )[0];
    const baseYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.baseHlpMint,
      fixture.baseMint,
      "hlp"
    )[0];
    const quoteYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.baseHlpMint,
      fixture.quoteMint,
      "hlp"
    )[0];
    const prefundLamports = Number(svm.minimumBalanceForRentExemption(0n));
    await connection.sendTransaction(
      new Transaction().add(
        SystemProgram.transfer({
          fromPubkey: payer.publicKey,
          toPubkey: baseYieldAccount,
          lamports: prefundLamports,
        }),
        SystemProgram.transfer({
          fromPubkey: payer.publicKey,
          toPubkey: quoteYieldAccount,
          lamports: prefundLamports,
        }),
        SystemProgram.transfer({
          fromPubkey: payer.publicKey,
          toPubkey: hlpSrlpAccount,
          lamports: prefundLamports,
        })
      ),
      [payer]
    );
    expect(svm.getAccount(baseYieldAccount)?.owner.toString()).to.equal(
      SystemProgram.programId.toString()
    );
    expect(svm.getAccount(quoteYieldAccount)?.owner.toString()).to.equal(
      SystemProgram.programId.toString()
    );
    expect(svm.getAccount(hlpSrlpAccount)?.owner.toString()).to.equal(
      SystemProgram.programId.toString()
    );

    const yieldAccountDefinition = idl.accounts.find(
      (account: { name: string }) => account.name === "YieldAccount"
    );
    expect(yieldAccountDefinition).to.not.equal(undefined);
    const sdkWrite = new DuskWrite({
      account: createDuskProgram({provider: program.provider}).account,
      provider: program.provider,
      programId: program.programId,
      methods: program.methods,
      idl: {
        instructions: program.idl.instructions,
        // The SDK checks instruction arguments against these definitions.
        types: program.idl.types,
        accounts: [{ ...yieldAccountDefinition, name: "yieldAccount" }],
      },
      coder: {
        accounts: {
          size: () => accountCoder.size("YieldAccount"),
        },
      },
    } as any);
    const depositArgs = { depositAmount: 1_000n, minHlpAmount: 1n };
    const depositOptions = {
      payer: payer.publicKey,
      owner: payer.publicKey,
      market: fixture.market,
      targetHlpMint: fixture.baseHlpMint,
      baseMint: fixture.baseMint,
      quoteMint: fixture.quoteMint,
      accounts: {
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount,
        ownerHlpAccount,
        hlpSrlpAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: payer.publicKey,
        program: SystemProgram.programId,
      },
    };
    const build = await sdkWrite.depositSingleSided(depositArgs, depositOptions);
    expect(build.setupInstructions).to.have.length(1);
    const depositInstruction = program.idl.instructions.find(
      (instruction: { name: string }) => instruction.name === "depositSingleSided"
    );
    const eventAuthorityIndex = depositInstruction?.accounts.findIndex(
      (account: { name: string }) => account.name === "eventAuthority"
    );
    const eventProgramIndex = depositInstruction?.accounts.findIndex(
      (account: { name: string }) => account.name === "program"
    );
    expect(eventAuthorityIndex).to.be.a("number").and.greaterThanOrEqual(0);
    expect(eventProgramIndex).to.be.a("number").and.greaterThanOrEqual(0);
    expect(build.actionInstruction.keys[eventAuthorityIndex!].pubkey.equals(eventAuthority())).to.equal(true);
    expect(build.actionInstruction.keys[eventProgramIndex!].pubkey.equals(DUSK_PROGRAM_ID)).to.equal(true);
    await connection.sendTransaction(build.transaction, [payer]);
    const openedEvent = cpiEvent(build.transaction, "hlpOpened");
    expect(openedEvent.market.toString()).to.equal(fixture.market.toString());
    expect(openedEvent.owner.toString()).to.equal(payer.publicKey.toString());
    expect(openedEvent.assetSide).to.equal(0);
    expect(openedEvent.depositAmount.toString()).to.equal("1000");
    expect(BigInt(openedEvent.borrowedAmount.toString()) > 0n).to.equal(true);
    expect(BigInt(openedEvent.srlpAmount.toString()) > 0n).to.equal(true);
    expect(BigInt(openedEvent.hlpAmount.toString()) > 0n).to.equal(true);

    const repeatedBuild = await sdkWrite.depositSingleSided(depositArgs, depositOptions);
    expect(repeatedBuild.setupInstructions).to.have.length(0);

    expect(svm.getAccount(baseYieldAccount)?.owner.toString()).to.equal(DUSK_PROGRAM_ID.toString());
    expect(svm.getAccount(quoteYieldAccount)?.owner.toString()).to.equal(DUSK_PROGRAM_ID.toString());
    expect(svm.getAccount(hlpSrlpAccount)?.owner.toString()).to.equal(TOKEN_2022_PROGRAM_ID.toString());
    const ownerHlp = await getAccount(
      connection as any,
      ownerHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(ownerHlp.amount > 0n).to.equal(true);
  });

  it("aggregates repeated base hLP opens into canonical vault srLP accounts", async function () {
    const fixture = await addBalancedLiquidity(50);
    const first = await openBaseHedge(fixture, 5_000);
    await openBaseHedge(fixture, 6_000, first.ownerBaseHlpAccount);

    const ownerHlp = await getAccount(
      connection as any,
      first.ownerBaseHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const vaultSrlp = await getAccount(
      connection as any,
      first.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(ownerHlp.amount).to.equal(11_000n);
    expect(vaultSrlp.amount).to.equal(15_555n);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_hlp_vault.srlp_shares.toNumber()).to.equal(15_555);
    expect(decoded.base_hlp_vault.hlp_supply.toNumber()).to.equal(11_000);
  });

  it("reconciles a partial direct hLP burn before pricing the next deposit", async function () {
    const fixture = await addBalancedLiquidity(92);
    const first = await openBaseHedge(fixture, 10_000);
    await burnHlpDirectly(fixture.baseHlpMint, first.ownerBaseHlpAccount, 9_999n);

    const liveAfterBurn = await getAccount(
      connection as any,
      first.ownerBaseHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(liveAfterBurn.amount).to.equal(1n);

    await openBaseHedge(fixture, 6_000, first.ownerBaseHlpAccount);
    const liveAfterDeposit = await getAccount(
      connection as any,
      first.ownerBaseHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_hlp_vault.hlp_supply.toString()).to.equal(liveAfterDeposit.amount.toString());
    expect(decoded.base_hlp_vault.forfeited_hlp_supply.toNumber()).to.equal(9_999);
    // A deposit smaller than the original stake still receives its ordinary share count.
    expect(Number(liveAfterDeposit.amount - liveAfterBurn.amount)).to.be.closeTo(6_000, 1);
  });

  it("lets the final legitimate hLP atom exit after every other atom was burned directly", async function () {
    const fixture = await addBalancedLiquidity(93);
    const hedge = await openBaseHedge(fixture, 10_000);
    await burnHlpDirectly(fixture.baseHlpMint, hedge.ownerBaseHlpAccount, 9_999n);

    const ownerBefore = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount;
    const before = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    const revenue = (m: any) => BigInt(m.base_side.fees.swap_protocol_fee_liability.toString())
      + BigInt(m.base_side.fees.swap_buyback_fee_liability.toString());
    const tx = await program.methods
      .withdrawSingleSided({
        hlpAmount: new BN(1),
        minTargetAmountOut: new BN(0),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount,
        baseYieldAccount: hedge.baseYieldAccount,
        quoteYieldAccount: hedge.quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);

    const liveAfterExit = await getAccount(
      connection as any,
      hedge.ownerBaseHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const vaultSrlpAfterExit = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    const ownerCredit = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount - ownerBefore;
    expect(Number(ownerCredit)).to.be.within(0, 1);
    const booked = revenue(decoded) - revenue(before);
    expect(BigInt(cpiEvent(tx, "hlpClosed").forfeitedPrincipal.toString())).to.equal(booked);
    expect(Number(booked)).to.be.closeTo(9_999, 1);
    expect(decoded.base_hlp_vault.forfeited_hlp_supply.toNumber()).to.equal(0);
    expect(liveAfterExit.amount).to.equal(0n);
    expect(vaultSrlpAfterExit.amount).to.equal(0n);
    expect(decoded.base_hlp_vault.hlp_supply.toNumber()).to.equal(0);
    expect(decoded.base_hlp_vault.srlp_shares.toNumber()).to.equal(0);
  });

  it("recovers a fully burned hLP side as protocol revenue and admits a fresh cohort", async function () {
    const fixture = await addBalancedLiquidity(94);
    const hedge = await openBaseHedge(fixture, 10_000);
    await burnHlpDirectly(fixture.baseHlpMint, hedge.ownerBaseHlpAccount, 10_000n);
    const decode = () => accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    const before = decode();
    expect(before.base_hlp_vault.hlp_supply.toString()).to.equal("10000");
    expect(before.base_hlp_vault.debt_shares.toString()).to.not.equal("0");
    const revenue = (market: any) =>
      BigInt(market.base_side.fees.swap_protocol_fee_liability.toString()) +
      BigInt(market.base_side.fees.swap_buyback_fee_liability.toString());
    const custody = (market: any) => BigInt(market.base_side.fees.swap_fee_custody_balance.toString());
    const ownerBaseBefore = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount;

    // No holder remains, so anyone closes the side for the whole stored
    // supply with a zero minimum; the vault unwinds and pays nobody.
    const withdraw = (hlpAmount: number, minTargetAmountOut: number) => program.methods
      .withdrawSingleSided({ hlpAmount: new BN(hlpAmount), minTargetAmountOut: new BN(minTargetAmountOut) })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount,
        baseYieldAccount: hedge.baseYieldAccount,
        quoteYieldAccount: hedge.quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    for (const [amount, minimum] of [[9_999, 0], [10_000, 1]]) {
      let rejected: unknown;
      try { await connection.sendTransaction(await withdraw(amount, minimum), [payer]); }
      catch (error) { rejected = error; }
      expect(rejected, `${amount}/${minimum}`).to.not.equal(undefined);
      svm.expireBlockhash();
    }
    const close = await withdraw(10_000, 0);
    await connection.sendTransaction(close, [payer]);
    const event = cpiEvent(close, "orphanedHlpClosed");
    const after = decode();
    expect(after.base_hlp_vault.hlp_supply.toString()).to.equal("0");
    expect(after.base_hlp_vault.srlp_shares.toString()).to.equal("0");
    expect(after.base_hlp_vault.debt_shares.toString()).to.equal("0");
    const booked = BigInt(event.protocolRevenue.toString());
    expect(booked > 0n).to.equal(true);
    expect(revenue(after) - revenue(before)).to.equal(booked);
    expect(custody(after) - custody(before)).to.equal(booked);
    expect((await getAccount(connection as any, fixture.ownerBaseAccount)).amount).to.equal(ownerBaseBefore);

    svm.expireBlockhash();
    await openBaseHedge(fixture, 5_000, hedge.ownerBaseHlpAccount);
    const live = (await getAccount(connection as any, hedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    expect(live > 0n).to.equal(true);
    expect(decode().base_hlp_vault.hlp_supply.toString()).to.equal(live.toString());
  });

  for (const taxed of [false, true]) it(`settles signed in-kind hLP exits and a paired inventory purchase with the SDK (${taxed ? "fees" : "SPL"})`, async function () {
    this.timeout(60_000);
    const programId = taxed ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
    const f = await addBalancedLiquidity(taxed ? 1809 : 178, marketConfig(), {
      baseDeposit: 1_000_000_000_000n, quoteDeposit: 1_000_000_000_000n, minSrlp: 1n,
      baseMint: 3_000_000_000_000n, quoteMint: 3_000_000_000_000n,
    }, 6, programId, taxed ? {
      base: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
      quote: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
    } : undefined);
    const base = await openBaseHedge(f, 100_000_000_000);
    const quote = await openQuoteHedge(f, 100_000_000_000);
    const sdk = new DuskHlpLiquidations(createDuskProgram({provider: program.provider}) as any, payer.publicKey);
    const mark = () => (accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any).amm.last_trade_price_e18.toString();
    const previewSwap = decodePreviewSwapReturnData(await simulateReturnData(
      await program.methods.previewSwap({exactAssetIn: new BN("21000000000")}).accounts({
        market: f.market, futarchyAuthority, assetInMint: f.baseMint, assetOutMint: f.quoteMint,
      }).transaction()
    ));
    expect(previewSwap.maturityFeeDebit.gtn(0)).to.equal(true);
    expect(previewSwap.inventoryFeeDebit.every(x => x.gtn(0))).to.equal(true);
    const balance = async (key: PublicKey) => (await getAccount(connection as any, key, undefined, programId)).amount;
    const receivedBefore = await balance(f.ownerQuoteAccount);
    await swapBaseForQuote(f, hlpSwapAccounts(f), 21_000_000_000, BigInt(previewSwap.netAmountOut.toString()));
    expect(await balance(f.ownerQuoteAccount) - receivedBefore).to.equal(BigInt(previewSwap.netAmountOut.toString()));
    const after = mark();
    const { hlpFundingLimit } = await sdk.program.account.market.fetch(f.market);
    for (const targetAsset of ["base", "quote"] as const) {
      const inventory = hlpSpotPosition(hlpFundingLimit, targetAsset);
      expect(inventory.base > 0n && inventory.quote < 0n).to.equal(true);
    }
    const units = 20_000_000_000n;
    for (const targetAsset of ["base", "quote"] as const) {
      const isBase = targetAsset === "base";
      const hedge = isBase ? base : quote;
      const ownerTargetAccount = isBase ? f.ownerBaseAccount : f.ownerQuoteAccount;
      const ownerOppositeAccount = isBase ? f.ownerQuoteAccount : f.ownerBaseAccount;
      const before = Buffer.from(svm.getAccount(f.market)!.data);
      const preview = await sdk.previewExit({market: f.market, targetAsset, hlpAmount: units});
      expect(Buffer.from(svm.getAccount(f.market)!.data).equals(before)).to.equal(true);
      const other = BigInt(preview.oppositeNet.toString());
      expect(isBase ? other < 0n : other > 0n).to.equal(true);
      expect(BigInt(preview.oppositeDebit.toString()) - other).to.equal(taxed ? 10_000n : 0n);
      const own = BigInt(preview.targetNet.toString());
      const build = (bound: bigint) => sdk.write.withdrawSingleSidedInKind({
        hlpAmount: units, minTargetAmountOut: own, ownerOppositeAccount, minOppositeNet: bound,
      }, {
        payer: payer.publicKey, owner: payer.publicKey, market: f.market, targetHlpMint: isBase ? f.baseHlpMint : f.quoteHlpMint,
        baseMint: f.baseMint, quoteMint: f.quoteMint,
        accounts: {
          futarchyAuthority, srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
          ownerTargetAccount, ownerHlpAccount: isBase ? base.ownerBaseHlpAccount : quote.ownerQuoteHlpAccount,
          hlpSrlpAccount: hedge.hlpSrlpAccount, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        },
      });
      const ownBefore = await balance(ownerTargetAccount), otherBefore = await balance(ownerOppositeAccount);
      const bad = await build(other + 1n);
      let failure: unknown;
      try { await connection.sendTransaction(bad.transaction, [payer]); } catch (e) { failure = e; }
      expect(String(failure)).to.include("SlippageExceeded");
      expect(Buffer.from(svm.getAccount(f.market)!.data).equals(before)).to.equal(true);
      await connection.sendTransaction((await build(other)).transaction, [payer]);
      expect(await balance(ownerTargetAccount)).to.equal(ownBefore + own);
      expect(await balance(ownerOppositeAccount)).to.equal(otherBefore + other);
    }
    // Simulations do not count toward top-level instruction CU coverage.
    const exitTx = await program.methods.previewHlpExit(0, new BN(units.toString())).accounts({
      market: f.market, futarchyAuthority, targetHlpMint: f.baseHlpMint, targetMint: f.baseMint, borrowedMint: f.quoteMint,
    }).transaction();
    exitTx.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({units: 400_000}));
    await connection.sendTransactionMeasured(exitTx, [payer]);
    trackV2Instruction("previewHlpExit", this.test?.title);
    trackV2Instruction("withdrawSingleSidedInKind", this.test?.title);
    const route = async (payment: boolean) => sdk.buildFlash({
      market: f.market, targetAsset: "base", buyer: payer.publicKey, maxSocializedLoss: 0n,
      route: c => [createTransferCheckedInstruction(f.ownerQuoteAccount, c.debtMint, c.repaymentVault,
        payer.publicKey, payment ? c.requiredPaymentCredit + (taxed ? 10_000n : 0n) : 1n, 6, [], programId)],
    });
    const bad = await route(false);
    const stub = new TransactionInstruction({programId: DUSK_PROGRAM_ID, data: Buffer.alloc(0),
      keys: bad.instructions.flatMap(ix => [...ix.keys, {pubkey: ix.programId, isWritable: false, isSigner: false}])});
    const hash = svm.getSlotHashes()[0];
    hash.slot = svm.getClock().slot; hash.hash = (await connection.getLatestBlockhash()).blockhash;
    svm.setSlotHashes([hash]);
    const plan = marketCreationLookupTablePlan({payer: payer.publicKey, recentSlot: Number(hash.slot), initializeMarketInstruction: stub});
    await connection.sendTransaction(new Transaction().add(plan.createInstruction), [payer]);
    for (const ix of plan.extendInstructions) await connection.sendTransaction(new Transaction().add(ix), [payer]);
    svm.warpToSlot(svm.getClock().slot + 1n);
    const lookup = new AddressLookupTableAccount({key: plan.address, state: AddressLookupTableAccount.deserialize(svm.getAccount(plan.address)!.data)});
    const settle = async (payment: boolean) => {
      svm.expireBlockhash();
      const built = await route(payment);
      const tx = new VersionedTransaction(new TransactionMessage({payerKey: payer.publicKey,
        recentBlockhash: (await connection.getLatestBlockhash()).blockhash, instructions: [...built.instructions]}).compileToV0Message([lookup]));
      tx.sign([payer]);
      expect(tx.serialize().length).to.be.at.most(1232);
      return connection.sendTransaction(tx);
    };
    const before = Buffer.from(svm.getAccount(f.market)!.data);
    let failure: unknown;
    try { await settle(false); } catch (e) { failure = e; }
    expect(String(failure)).to.include("InsufficientAmount");
    expect(Buffer.from(svm.getAccount(f.market)!.data).equals(before)).to.equal(true);
    const paidRescue = await settle(true);
    expect(paidRescue).to.exist;
    expect(mark()).to.equal(after);
    for (const targetAsset of ["base", "quote"] as const) {
      const exit = await sdk.previewExit({market: f.market, targetAsset, hlpAmount: units});
      expect(exit.oppositeNet.toString()).to.equal("0");
    }
  });

  it("closes base hLP by burning vault srLP, repaying quote debt, and returning base", async function () {
    const fixture = await addBalancedLiquidity(45);
    const ownerBaseBeforeOpen = await getAccount(connection as any, fixture.ownerBaseAccount);
    const hedge = await openBaseHedge(fixture);
    const ownerBaseBeforeClose = await getAccount(connection as any, fixture.ownerBaseAccount);

    const tx = await program.methods
      .withdrawSingleSided({
        hlpAmount: new BN(10_000),
        minTargetAmountOut: new BN(9_999),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount,
        ownerHlpAccount: hedge.ownerBaseHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount,
        baseYieldAccount: hedge.baseYieldAccount,
        quoteYieldAccount: hedge.quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("withdrawSingleSided", this.test?.title);

    const ownerBaseAfterClose = await getAccount(connection as any, fixture.ownerBaseAccount);
    const closedEvent = cpiEvent(tx, "hlpClosed");
    expect(closedEvent.market.toString()).to.equal(fixture.market.toString());
    expect(closedEvent.owner.toString()).to.equal(payer.publicKey.toString());
    expect(closedEvent.assetSide).to.equal(0);
    expect(closedEvent.hlpAmount.toString()).to.equal("10000");
    expect(closedEvent.amountOut.toString()).to.equal(
      (ownerBaseAfterClose.amount - ownerBaseBeforeClose.amount).toString()
    );
    expect(BigInt(closedEvent.srlpAmount.toString()) > 0n).to.equal(true);
    expect(BigInt(closedEvent.debtRepaid.toString()) > 0n).to.equal(true);
    // One atom rounds on exit.
    expect(ownerBaseAfterClose.amount).to.equal(ownerBaseBeforeOpen.amount - 1n);

    const ownerHlp = await getAccount(
      connection as any,
      hedge.ownerBaseHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const vaultSrlp = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(ownerHlp.amount).to.equal(0n);
    expect(vaultSrlp.amount).to.equal(0n);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(100_001);
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.equal(200_000);
    expect(decoded.base_side.shares.srlp_supply.toNumber()).to.equal(141_421);
    expect(decoded.quote_side.shares.srlp_supply.toNumber()).to.equal(141_421);
    expect(decoded.base_hlp_vault.srlp_shares.toNumber()).to.equal(0);
    expect(decoded.base_hlp_vault.hlp_supply.toNumber()).to.equal(0);
    expect(decoded.base_hlp_vault.debt_shares.toNumber()).to.equal(0);
  });

  it("opens and closes quote hLP by borrowing base and returning quote", async function () {
    const fixture = await addBalancedLiquidity(54);
    const ownerQuoteBeforeOpen = await getAccount(connection as any, fixture.ownerQuoteAccount);
    const hedge = await openQuoteHedge(fixture);
    trackV2Instruction("depositSingleSided", this.test?.title);

    const ownerQuoteAfterOpen = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerQuoteAfterOpen.amount).to.equal(ownerQuoteBeforeOpen.amount - 20_000n);

    const ownerHlp = await getAccount(
      connection as any,
      hedge.ownerQuoteHlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const vaultSrlp = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(ownerHlp.amount).to.equal(20_000n);
    expect(vaultSrlp.amount).to.equal(14_141n);

    let account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    let decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.quote_hlp_vault.srlp_shares.toNumber()).to.equal(14_141);
    expect(decoded.quote_hlp_vault.hlp_supply.toNumber()).to.equal(20_000);
    expect(decoded.quote_hlp_vault.debt_shares.toNumber()).to.be.greaterThan(0);

    const tx = await program.methods
      .withdrawSingleSided({
        hlpAmount: new BN(20_000),
        minTargetAmountOut: new BN(19_990),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        targetHlpMint: fixture.quoteHlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerQuoteAccount,
        ownerHlpAccount: hedge.ownerQuoteHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount,
        baseYieldAccount: hedge.baseYieldAccount,
        quoteYieldAccount: hedge.quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("withdrawSingleSided", this.test?.title);

    const ownerQuoteAfterClose = await getAccount(connection as any, fixture.ownerQuoteAccount);
    // 14,141 srLP claims all but an atom or two of the 20,000 that bought it.
    expect(Number(ownerQuoteBeforeOpen.amount - ownerQuoteAfterClose.amount)).to.be.within(1, 2);

    account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(100_000);
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.be.within(200_000, 200_002);
    expect(decoded.quote_hlp_vault.srlp_shares.toNumber()).to.equal(0);
    expect(decoded.quote_hlp_vault.hlp_supply.toNumber()).to.equal(0);
    expect(decoded.quote_hlp_vault.debt_shares.toNumber()).to.equal(0);
  });

  it("keeps permanent junior backing after the last senior exits and admits new liquidity", async function () {
    const unit = 1_000_000;
    const config = marketConfig();
    config.swapFeeBps = 25;
    config.amm.peakAmplificationNad = new BN(3_000_000_000);
    config.amm.coreHalfWidthBps = 250;
    config.amm.fadeWidthBps = 500;
    const f = await addBalancedLiquidity(301, config, {
      baseDeposit: 1_000 * unit, quoteDeposit: 1_000 * unit,
      minSrlp: 1, baseMint: 5_000 * unit, quoteMint: 5_000 * unit,
    });
    await swapBaseForQuote(f, [], 150 * unit, 1);
    const baseYieldAccount = deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0];
    const quoteYieldAccount = deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0];
    const liquidityAccounts = {market:f.market,owner:payer.publicKey,baseMint:f.baseMint,quoteMint:f.quoteMint,
      srlpMint:f.srlpMint,baseReserveVault:f.baseReserveVault,quoteReserveVault:f.quoteReserveVault,
      ownerBaseAccount:f.ownerBaseAccount,ownerQuoteAccount:f.ownerQuoteAccount,ownerSrlpAccount:f.ownerSrlpAccount,
      baseYieldAccount,quoteYieldAccount,tokenProgram:TOKEN_PROGRAM_ID,token2022Program:TOKEN_2022_PROGRAM_ID,
      eventAuthority:eventAuthority(),program:DUSK_PROGRAM_ID};
    const balance = await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID);
    // The last senior exit takes the whole pool, swapped balances included;
    // the breaker would spread it over days.
    standOutflowBalances(f.market);
    svm.warpToSlot(svm.getClock().slot + 1n);
    svm.expireBlockhash();
    await connection.sendTransaction(await program.methods.removeLiquidity({srlpAmount:new BN(balance.amount.toString()),
      minBaseAmountOut:new BN(0),minQuoteAmountOut:new BN(0)}).accounts(liquidityAccounts).transaction(),[payer]);
    const empty = accountCoder.decode("Market",Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(empty.base_side.shares.srlp_supply.eq(empty.tranches.junior_reserve_shares.add(new BN(1000)))).to.equal(true);
    expect(empty.tranches.junior_reserve_shares.gt(new BN(0))).to.equal(true);
    expect(empty.amm.initialized).to.equal(true);
    const emptyPreview = program.coder.types.decode("marketPreview", await simulateReturnData(
      await program.methods.previewMarket().accounts({market:f.market}).transaction())) as any;
    expect(emptyPreview.amm.initialized).to.equal(true);
    expect(emptyPreview.base.srlpSupply.eq(empty.base_side.shares.srlp_supply)).to.equal(true);
    expect(emptyPreview.base.spotPriceE18.gt(new BN(0))).to.equal(true);
    expect(emptyPreview.quote.spotPriceE18.gt(new BN(0))).to.equal(true);
    const args = {baseDepositAmount:new BN(200 * unit),quoteDepositAmount:new BN(200 * unit)};
    const previewTx = await program.methods.previewAddLiquidity(args)
      .accounts({market:f.market,baseMint:f.baseMint,quoteMint:f.quoteMint}).transaction();
    const quote = program.coder.types.decode("addLiquidityPreview",await simulateReturnData(previewTx)) as any;
    expect(quote.srlpAmount.gt(new BN(0))).to.equal(true);
    await connection.sendTransaction(await program.methods.addLiquidity({...args,minSrlpAmount:quote.srlpAmount})
      .accounts({...liquidityAccounts,futarchyAuthority,systemProgram:SystemProgram.programId}).transaction(),[payer]);
    const seeded = accountCoder.decode("Market",Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(seeded.amm.initialized).to.equal(true);
    expect(seeded.base_side.shares.srlp_supply.sub(empty.base_side.shares.srlp_supply).eq(quote.srlpAmount)).to.equal(true);
    expect(seeded.base_side.reserves.cash_reserve.sub(empty.base_side.reserves.cash_reserve).eq(quote.baseReserveCredit)).to.equal(true);
    expect(seeded.quote_side.reserves.cash_reserve.sub(empty.quote_side.reserves.cash_reserve).eq(quote.quoteReserveCredit)).to.equal(true);
    const swap = await swapBaseForQuote(f, [], unit, 1);
    expect(cpiEvent(swap.transaction,"swapExecuted").amountOut.gt(new BN(0))).to.equal(true);
  });

  it("prices srLP entry including retained recenter surcharge, matching its preview", async function () {
    const f = await addBalancedLiquidity(252);
    // Retained surcharge: atoms in the reserve vaults owned by the protected
    // recenter ledger rather than by srLP principal.
    const [baseBucket, quoteBucket] = [5_000n, 10_000n];
    await mintTo(connection as any, payer, f.baseMint, f.baseReserveVault, payer, baseBucket);
    await mintTo(connection as any, payer, f.quoteMint, f.quoteReserveVault, payer, quoteBucket);
    const account = svm.getAccount(f.market)!;
    const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
    market.base_side.reserves.protected_recenter_reserve = new BN(baseBucket.toString());
    market.quote_side.reserves.protected_recenter_reserve = new BN(quoteBucket.toString());
    const body = Buffer.alloc(account.data.length - 8);
    const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
    svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length)])) });
    svm.expireBlockhash();

    const supply = BigInt(market.base_side.shares.srlp_supply.toString());
    const baseReserve = BigInt(market.base_side.reserves.live_reserve.toString());
    const quoteReserve = BigInt(market.quote_side.reserves.live_reserve.toString());
    const [baseIn, quoteIn] = [100_000n, 200_000n];
    const withoutBucket = [baseIn * supply / baseReserve, quoteIn * supply / quoteReserve].reduce((a, b) => (a < b ? a : b));
    const preview = decodePreviewAddLiquidityReturnData(await simulateReturnData(await program.methods
      .previewAddLiquidity({ baseDepositAmount: new BN(baseIn.toString()), quoteDepositAmount: new BN(quoteIn.toString()) })
      .accounts({ market: f.market, baseMint: f.baseMint, quoteMint: f.quoteMint })
      .transaction())) as any;
    const quoted = BigInt(preview.srlpAmount.toString());
    // Both sides carry a 5% bucket, so the entry buys 1/1.05 of the shares.
    const expected = withoutBucket * 100n / 105n;
    expect(quoted <= expected && quoted + 1n >= expected, `${quoted} vs ${expected}`).to.equal(true);

    const yieldAccounts = {
      baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
    };
    const common = {
      market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
      baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, ownerBaseAccount: f.ownerBaseAccount,
      ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount, ...yieldAccounts,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    };
    const srlpBefore = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const baseBefore = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
    const quoteBefore = (await getAccount(connection as any, f.ownerQuoteAccount)).amount;
    await connection.sendTransaction(await program.methods.addLiquidity({
      baseDepositAmount: new BN(baseIn.toString()), quoteDepositAmount: new BN(quoteIn.toString()), minSrlpAmount: preview.srlpAmount,
    }).accounts({ ...common, futarchyAuthority, systemProgram: SystemProgram.programId }).transaction(), [payer]);
    const minted = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount - srlpBefore;
    expect(minted).to.equal(quoted);

    // Leaving before the bucket is deployed returns less than the entry paid;
    // the premium stays with the holders of record.
    svm.expireBlockhash();
    await connection.sendTransaction(await program.methods.removeLiquidity({
      srlpAmount: new BN(minted.toString()), minBaseAmountOut: new BN(0), minQuoteAmountOut: new BN(0),
    }).accounts(common).transaction(), [payer]);
    expect((await getAccount(connection as any, f.ownerBaseAccount)).amount < baseBefore).to.equal(true);
    expect((await getAccount(connection as any, f.ownerQuoteAccount)).amount < quoteBefore).to.equal(true);
  });

  it("deploys a due, funded recenter before pricing an srLP entry", async function () {
    const config = marketConfig();
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    const f = await addBalancedLiquidity(253, config);
    // A real trade lifts spot above the centre. The controller follows the
    // price EMA only as far as spot.
    await swapQuoteForBase(f, [], 10_000, 1);
    const spot = BigInt((decodePreviewMarketReturnData(await simulateReturnData(
      await program.methods.previewMarket().accounts({ market: f.market }).transaction())) as any).base.spotPriceE18.toString());
    const [baseBucket, quoteBucket] = [20_000n, 40_000n];
    await mintTo(connection as any, payer, f.baseMint, f.baseReserveVault, payer, baseBucket);
    await mintTo(connection as any, payer, f.quoteMint, f.quoteReserveVault, payer, quoteBucket);
    const decode = () => accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    const account = svm.getAccount(f.market)!;
    const market = decode();
    const center = BigInt(market.amm.center_price_e18.toString());
    expect(spot > center + center / 100n, `spot ${spot} center ${center}`).to.equal(true);
    market.base_side.reserves.protected_recenter_reserve = new BN(baseBucket.toString());
    market.quote_side.reserves.protected_recenter_reserve = new BN(quoteBucket.toString());
    // The price EMA sits beyond spot, so the next operation in a later slot
    // takes one funded controller step toward spot.
    market.amm.price_ema_e18 = new BN((center * 2n).toString());
    const body = Buffer.alloc(account.data.length - 8);
    const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
    svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length)])) });
    svm.warpToSlot(svm.getClock().slot + 1n);
    svm.expireBlockhash();

    const [baseIn, quoteIn] = [100_000n, 200_000n];
    const preview = decodePreviewAddLiquidityReturnData(await simulateReturnData(await program.methods
      .previewAddLiquidity({ baseDepositAmount: new BN(baseIn.toString()), quoteDepositAmount: new BN(quoteIn.toString()) })
      .accounts({ market: f.market, baseMint: f.baseMint, quoteMint: f.quoteMint })
      .transaction())) as any;
    const srlpBefore = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const tx = await program.methods.addLiquidity({
      baseDepositAmount: new BN(baseIn.toString()), quoteDepositAmount: new BN(quoteIn.toString()), minSrlpAmount: preview.srlpAmount,
    }).accounts({
      market: f.market, futarchyAuthority, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
      baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, ownerBaseAccount: f.ownerBaseAccount,
      ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
      baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    const { computeUnits } = await connection.sendTransactionMeasured(tx, [payer]);
    console.log(`      add_liquidity with a controller recenter: ${computeUnits.toLocaleString()} CU`);

    const after = decode();
    // The bucket reached the holders of record before the entry was priced.
    expect(after.base_side.reserves.protected_recenter_reserve.toString()).to.equal("0");
    expect(after.quote_side.reserves.protected_recenter_reserve.toString()).to.equal("0");
    const newCenter = BigInt(after.amm.center_price_e18.toString());
    expect(newCenter > center && newCenter <= spot, `centre ${center} -> ${newCenter}, spot ${spot}`).to.equal(true);
    const minted = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount - srlpBefore;
    expect(minted.toString()).to.equal(preview.srlpAmount.toString());
    // With the bucket deployed, the entry pays no premium.
    const supply = BigInt(market.base_side.shares.srlp_supply.toString());
    const baseReserve = BigInt(market.base_side.reserves.live_reserve.toString()) + baseBucket;
    const quoteReserve = BigInt(market.quote_side.reserves.live_reserve.toString()) + quoteBucket;
    const unpriced = [baseIn * supply / baseReserve, quoteIn * supply / quoteReserve].reduce((a, b) => (a < b ? a : b));
    expect(minted <= unpriced && minted + 1n >= unpriced, `${minted} vs ${unpriced}`).to.equal(true);
  });

  it("removes matched srLP liquidity and returns pro-rata reserves", async function () {
    const fixture = await addBalancedLiquidity(46);
    const ownerBaseBefore = await getAccount(connection as any, fixture.ownerBaseAccount);
    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);

    const tx = await program.methods
      .removeLiquidity({
        srlpAmount: new BN(1_000),
        minBaseAmountOut: new BN(707),
        minQuoteAmountOut: new BN(1_414),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerBaseAccount: fixture.ownerBaseAccount,
        ownerQuoteAccount: fixture.ownerQuoteAccount,
        ownerSrlpAccount: fixture.ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.baseMint,
          "srlp"
        )[0],
        quoteYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.quoteMint,
          "srlp"
        )[0],
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("removeLiquidity", this.test?.title);

    const ownerBaseAfter = await getAccount(connection as any, fixture.ownerBaseAccount);
    const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerBaseAfter.amount).to.equal(ownerBaseBefore.amount + 707n);
    expect(ownerQuoteAfter.amount).to.equal(ownerQuoteBefore.amount + 1_414n);

    const srlpAccount = await getAccount(
      connection as any,
      fixture.ownerSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(srlpAccount.amount).to.equal(139_280n);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(99_293);
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.equal(198_586);
    expect(decoded.base_side.shares.srlp_supply.toNumber()).to.equal(140_421);
    expect(decoded.quote_side.shares.srlp_supply.toNumber()).to.equal(140_421);
    const baseReserveVault = await getAccount(connection as any, fixture.baseReserveVault);
    const quoteReserveVault = await getAccount(connection as any, fixture.quoteReserveVault);
    expect(baseReserveVault.amount).to.equal(
      BigInt(decoded.base_side.reserves.cash_reserve.toString()) +
        BigInt(decoded.base_side.fees.swap_fee_custody_balance.toString())
    );
    expect(quoteReserveVault.amount).to.equal(
      BigInt(decoded.quote_side.reserves.cash_reserve.toString()) +
        BigInt(decoded.quote_side.fees.swap_fee_custody_balance.toString())
    );
  });

  it("allows srLP exits through the normal liquidity path", async function () {
    const fixture = await addBalancedLiquidity(59);
    const ownerBaseBefore = await getAccount(connection as any, fixture.ownerBaseAccount);
    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);

    const tx = await program.methods
      .removeLiquidity({
        srlpAmount: new BN(20_000),
        minBaseAmountOut: new BN(14_000),
        minQuoteAmountOut: new BN(28_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        baseMint: fixture.baseMint,
        quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint,
        baseReserveVault: fixture.baseReserveVault,
        quoteReserveVault: fixture.quoteReserveVault,
        ownerBaseAccount: fixture.ownerBaseAccount,
        ownerQuoteAccount: fixture.ownerQuoteAccount,
        ownerSrlpAccount: fixture.ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.baseMint,
          "srlp"
        )[0],
        quoteYieldAccount: deriveYieldAccountAddress(
          fixture.market,
          payer.publicKey,
          fixture.srlpMint,
          fixture.quoteMint,
          "srlp"
        )[0],
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("removeLiquidity", this.test?.title);

    const ownerBaseAfter = await getAccount(connection as any, fixture.ownerBaseAccount);
    const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerBaseAfter.amount - ownerBaseBefore.amount).to.equal(14_142n);
    expect(ownerQuoteAfter.amount - ownerQuoteBefore.amount).to.equal(28_284n);
  });

  it("swaps through the Dusk market and routes non-compounding swap fees", async function () {
    const fixture = await addBalancedLiquidity(47);
    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);
    const sameSlot = svm.getClock().slot;

    const ordinaryAccount = svm.getAccount(fixture.market);
    expect(ordinaryAccount).to.not.equal(null);
    const ordinary = accountCoder.decode("Market", Buffer.from(ordinaryAccount!.data)) as any;
    const ordinaryBaseMint = svm.getAccount(fixture.baseMint);
    const ordinaryQuoteMint = svm.getAccount(fixture.quoteMint);
    expect(ordinaryBaseMint).to.not.equal(null);
    expect(ordinaryQuoteMint).to.not.equal(null);
    expect(new PublicKey(ordinaryBaseMint!.owner).equals(TOKEN_PROGRAM_ID)).to.equal(true);
    expect(new PublicKey(ordinaryQuoteMint!.owner).equals(TOKEN_PROGRAM_ID)).to.equal(true);
    expect(ordinary.debt.fixed_base_shares.isZero()).to.equal(true);
    expect(ordinary.debt.fixed_quote_shares.isZero()).to.equal(true);
    expect(ordinary.debt.isolated_base_shares.isZero()).to.equal(true);
    expect(ordinary.debt.isolated_quote_shares.isZero()).to.equal(true);
    expect(ordinary.base_hlp_vault.hlp_supply.isZero()).to.equal(true);
    expect(ordinary.quote_hlp_vault.hlp_supply.isZero()).to.equal(true);
    expect(ordinary.base_hlp_vault.residual_exposure.isZero()).to.equal(true);
    expect(ordinary.quote_hlp_vault.residual_exposure.isZero()).to.equal(true);
    expect(ordinary.amm.concentrated_curve_cache.peak_amplification_nad.toString()).to.equal(
      "1000000000"
    );
    expect(ordinary.amm.concentrated_curve_cache.core_half_width_bps).to.equal(0);
    expect(ordinary.amm.concentrated_curve_cache.fade_width_bps).to.equal(0);
    expect(ordinary.config.amm.adjustment_step_nad.toString()).to.equal("1000000");
    expect(ordinary.amm.deferred_controller_target.kind).to.equal(0);
    expect(ordinary.amm.last_observation_slot.toString()).to.equal(sameSlot.toString());

    const sameSlotMeasurement = await swapBaseForQuote(fixture);
    expect(svm.getClock().slot).to.equal(sameSlot);
    recordSwapComputeScenario("cpmm_same_slot", sameSlotMeasurement);
    trackV2Instruction("swap", this.test?.title);

    const swapEvent = cpiEvent(sameSlotMeasurement.transaction, "swapExecuted");
    await expectSwapMarketState(swapEvent, fixture.market);
    expect(swapEvent.market.toString()).to.equal(fixture.market.toString());
    expect(swapEvent.trader.toString()).to.equal(payer.publicKey.toString());
    expect(swapEvent.origin).to.deep.equal({ spot: {} });
    expect(swapEvent.actor.equals(payer.publicKey)).to.equal(true);
    expect(swapEvent.position).to.equal(null);
    expect(swapEvent.assetInSide).to.equal(0);
    expect(swapEvent.amountIn.toString()).to.equal("1000");
    expect(swapEvent.amountOut.toString()).to.equal("1974");
    expect(swapEvent.amountInAfterFee.toString()).to.equal("997");
    expect(swapEvent.baseFee.toString()).to.equal("3");
    expect(swapEvent.divergenceFee.toString()).to.equal("0");
    expect(swapEvent.volatilityFee.toString()).to.equal("0");
    expect(swapEvent.retainedFee.toString()).to.equal("0");
    expect(swapEvent.baseLiveReserve.toString()).to.equal("100997");
    expect(swapEvent.quoteLiveReserve.toString()).to.equal("198026");

    const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerQuoteAfter.amount).to.equal(ownerQuoteBefore.amount + 1_974n);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.reserves.live_reserve.toNumber()).to.equal(100_997);
    expect(decoded.quote_side.reserves.live_reserve.toNumber()).to.equal(198_026);
    expect(decoded.base_side.fees.swap_fee_liability.toNumber()).to.equal(3);
    expect(decoded.base_side.fees.unallocated_swap_fee_liability.toNumber()).to.equal(0);
    expect(decoded.base_side.fees.swap_fee_custody_balance.toNumber()).to.equal(3);
    const baseReserveVault = await getAccount(connection as any, fixture.baseReserveVault);
    expect(baseReserveVault.amount).to.equal(
      BigInt(decoded.base_side.reserves.cash_reserve.toString()) +
        BigInt(decoded.base_side.fees.swap_fee_custody_balance.toString())
    );

    const advancedSlot = svm.getClock().slot + 1n;
    svm.warpToSlot(advancedSlot);
    const advancedSlotMeasurement = await swapBaseForQuote(fixture, [], 1_000, 1);
    recordSwapComputeScenario("cpmm_advanced_slot", advancedSlotMeasurement);
  });

  it("executes and previews the Dusk Concentrated AMM on SBF", async function () {
    const config = marketConfig();
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    const fixture = await addBalancedLiquidity(75, config, {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });
    expect(currentConcentrationDeltaNad(fixture) < 100_000_000n).to.equal(true);

    const preview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({
            exactAssetIn: new BN(1_000_000),
          })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewSwap", this.test?.title);

    const marketBeforeSubmittedPreview = svm.getAccount(fixture.market);
    expect(marketBeforeSubmittedPreview).to.not.equal(null);
    const submittedPreviewTx = await program.methods
      .previewSwap({
        exactAssetIn: new BN(1_000_000),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        assetInMint: fixture.baseMint,
        assetOutMint: fixture.quoteMint,
      })
      .transaction();
    await connection.sendTransaction(submittedPreviewTx, [payer]);
    const marketAfterSubmittedPreview = svm.getAccount(fixture.market);
    expect(marketAfterSubmittedPreview).to.not.equal(null);
    expect(Buffer.from(marketAfterSubmittedPreview!.data)).to.deep.equal(
      Buffer.from(marketBeforeSubmittedPreview!.data)
    );

    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);
    const centeredMeasurement = await swapBaseForQuote(fixture, [], 1_000_000, 1);
    expect(currentConcentrationDeltaNad(fixture) < 100_000_000n).to.equal(true);
    recordSwapComputeScenario("concentrated_centered", centeredMeasurement);
    await expectSwapMarketState(cpiEvent(centeredMeasurement.transaction, "swapExecuted"), fixture.market);
    trackV2Instruction("swap", this.test?.title);
    const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);

    expect(ownerQuoteAfter.amount - ownerQuoteBefore.amount).to.equal(
      BigInt(preview.amountOut.toString())
    );
    // Near the initialized center, the concentrated curve must provide tighter execution than
    // the same reserves' zero-concentrated-liquidity CPMM output (1,974,316 raw quote units).
    expect(preview.amountOut.toNumber()).to.be.greaterThan(1_974_316);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.amm.concentrated_curve_cache.peak_amplification_nad.toString()).to.equal(
      config.amm.peakAmplificationNad.toString()
    );
    expect(decoded.amm.concentrated_curve_cache.core_half_width_bps).to.equal(config.amm.coreHalfWidthBps);
    expect(decoded.amm.concentrated_curve_cache.fade_width_bps).to.equal(config.amm.fadeWidthBps);
  });

  it("measures concentrated transition and shifted-CPMM tail swap paths", async function () {
    const config = marketConfig();
    config.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    const amounts = {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    };
    const transition = await addBalancedLiquidity(94, config, amounts);
    const transitionMeasurement = await swapBaseForQuote(transition, [], 30_000_000, 1);
    recordSwapComputeScenario("concentrated_transition", transitionMeasurement);

    const tail = await addBalancedLiquidity(95, config, amounts);
    // Enter the outer branch outside the measurement. The named sample below
    // starts and ends in the shifted-CPMM tail; it is not a center-to-tail solve.
    await swapBaseForQuote(tail, [], 120_000_000, 1);
    const tailInput = 1_000_000n;
    const ownerQuoteBeforeTail = await getAccount(connection as any, tail.ownerQuoteAccount);
    const tailMeasurement = await swapBaseForQuote(tail, [], tailInput, 1);
    const ownerQuoteAfterTail = await getAccount(connection as any, tail.ownerQuoteAccount);
    // Tail execution is constant-product over shifted curve coordinates, not
    // over raw live reserves. The curve module pins the exact formula; this
    // integration check only needs to prove a positive executable output.
    expect(ownerQuoteAfterTail.amount - ownerQuoteBeforeTail.amount > 0n).to.equal(true);
    recordSwapComputeScenario("concentrated_tail", tailMeasurement);
    await expectSwapMarketState(cpiEvent(tailMeasurement.transaction, "swapExecuted"), tail.market);
  });

  it("measures swaps and a leverage opening at realistic prices", async function () {
    // The price-2 fixtures above keep every price conversion on native u64
    // divisions. A SOL/USDC-like market, 9-decimal base and 6-decimal quote
    // with 1,000 SOL against 150,000 USDC, prices at 150, and each
    // measurement runs a slot after the last so the price EMAs refresh.
    const solUsdc = {
      baseDeposit: 1_000_000_000_000n,
      quoteDeposit: 150_000_000_000n,
      minSrlp: 1,
      baseMint: 2_000_000_000_000n,
      quoteMint: 300_000_000_000n,
    };
    // The leverage opening below is measured on this market, so its mints
    // and position ID are fixed.
    const cpmm = await addBalancedLiquidity(
      900, marketConfig(), solUsdc, { base: 9, quote: 6 }, TOKEN_PROGRAM_ID,
      await fixedAssetMints("open_leverage_sol_usdc_150", { base: 9, quote: 6 })
    );
    svm.warpToSlot(svm.getClock().slot + 1n);
    const cpmmSwap = await swapBaseForQuote(cpmm, [], 1_000_000_000n, 1);
    recordPricedComputeScenario("cpmm_sol_usdc_150", cpmmSwap);
    trackV2Instruction("swap", this.test?.title);
    await expectSwapMarketState(cpiEvent(cpmmSwap.transaction, "swapExecuted"), cpmm.market);

    const concentratedConfig = marketConfig();
    concentratedConfig.amm.peakAmplificationNad = new BN("4000000000");
    concentratedConfig.amm.coreHalfWidthBps = 100;
    concentratedConfig.amm.fadeWidthBps = 400;
    const concentrated = await addBalancedLiquidity(901, concentratedConfig, solUsdc, { base: 9, quote: 6 });
    svm.warpToSlot(svm.getClock().slot + 1n);
    const concentratedSwap = await swapBaseForQuote(concentrated, [], 1_000_000_000n, 1);
    recordPricedComputeScenario("concentrated_sol_usdc_150", concentratedSwap);
    await expectSwapMarketState(cpiEvent(concentratedSwap.transaction, "swapExecuted"), concentrated.market);

    // 100 USDC of margin at 2x buys SOL on quote debt.
    svm.warpToSlot(svm.getClock().slot + 1n);
    const { measurement: opening } = await openQuoteDebtLeverage(
      cpmm, 100_000_000, [], 20_000, 1, false, undefined,
      fixedKeypair("open_leverage_sol_usdc_150:position_id").publicKey
    );
    recordPricedComputeScenario("open_leverage_sol_usdc_150", opening);
    trackV2Instruction("openLeverage", this.test?.title);
    expect(opening.computeUnits < LITESVM_COMPUTE_UNIT_LIMIT).to.equal(true);

    // ETH/USDC-like: an 18-decimal base and a 6-decimal quote, 10 ETH against
    // 30,000 USDC, a price of 3,000 on an 18-decimal amount scale.
    const ethUsdc = await addBalancedLiquidity(903, marketConfig(), {
      baseDeposit: 10_000_000_000_000_000_000n,
      quoteDeposit: 30_000_000_000n,
      minSrlp: 1,
      baseMint: 15_000_000_000_000_000_000n,
      quoteMint: 60_000_000_000n,
    }, { base: 18, quote: 6 });
    svm.warpToSlot(svm.getClock().slot + 1n);
    const ethSwap = await swapBaseForQuote(ethUsdc, [], 100_000_000_000_000_000n, 1);
    recordPricedComputeScenario("cpmm_eth_usdc_18_6_decimals", ethSwap);
    await expectSwapMarketState(cpiEvent(ethSwap.transaction, "swapExecuted"), ethUsdc.market);
  });

  // The first mainnet market's settings: 10x with a base hLP vault and both
  // dynamic fees. Each quote prices the divergence surcharge
  // along its path, and an opening quotes the curve four times, so this costs
  // far more than the same trades on the static-fee fixtures.
  it("measures a swap and a leverage opening with every dynamic fee on", async function () {
    const config = marketConfig();
    config.swapFeeBps = 25;
    config.divergenceFeeShareCapBps = 30;
    config.volatilityFeeShareCapBps = 20;
    Object.assign(config.amm, {
      peakAmplificationNad: new BN("10000000000"), coreHalfWidthBps: 150, fadeWidthBps: 475,
      centerEmaHalfLifeMs: new BN(600_000), volatilityHalfLifeMs: new BN(600_000),
      volatilityShockCapNad: new BN(1_000_000_000), volatilityCapNad: new BN(1_000_000_000),
      divergenceFeeCoefficientNad: new BN(3_000_000), volatilityFeeCoefficientNad: new BN(2_000_000),
    });
    const label = "dynamic_fees_hlp";
    const fixture = await addBalancedLiquidity(930, config, {
      baseDeposit: 800_000_000, quoteDeposit: 1_500_000_000, minSrlp: 1,
      baseMint: 5_000_000_000, quoteMint: 5_000_000_000,
    }, 6, TOKEN_PROGRAM_ID, await fixedAssetMints(label, { base: 6, quote: 6 }));
    await openBaseHedge(fixture, 12_000_000);
    const remaining = hlpSwapAccounts(fixture);
    for (const amount of [20_000_000, 5_000_000]) {
      svm.warpToSlot(svm.getClock().slot + 300n);
      svm.expireBlockhash();
      const swap = await swapBaseForQuote(fixture, remaining, amount, 1);
      recordPricedComputeScenario("swap_dynamic_fees_hlp", swap);
    }
    trackV2Instruction("swap", this.test?.title);
    svm.warpToSlot(svm.getClock().slot + 300n);
    svm.expireBlockhash();
    const { measurement: opening } = await openQuoteDebtLeverage(
      fixture, 5_000_000, remaining, 20_000, 1, false, undefined, fixedKeypair(`${label}:position_id`).publicKey
    );
    recordPricedComputeScenario("open_leverage_dynamic_fees_hlp", opening);
    trackV2Instruction("openLeverage", this.test?.title);
  });

  it("retains a concentrated dynamic surcharge as recentering principal on SBF", async function () {
    const config = marketConfig();
    config.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.divergenceFeeShareCapBps = 5_000 - MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    config.amm.adjustmentStepNad = new BN("10000000");
    config.amm.divergenceFeeCoefficientNad = new BN("10000000000");
    const fixture = await addBalancedLiquidity(76, config, {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });

    // A centered pool has no pending center move, so the first outward swap
    // distributes its surcharge. Once the EMA follows the off-center price,
    // the next permitted center step needs a protected budget: the arming
    // swap values that unfunded move and retention turns on for the quotes
    // that follow in the same slot.
    const firstSwap = await swapBaseForQuote(fixture, [], 5_000_000, 1);
    trackV2Instruction("swap", this.test?.title);
    const firstEvent = cpiEvent(firstSwap.transaction, "swapExecuted");
    expect(firstEvent.divergenceFee.gt(new BN(0))).to.equal(true);
    expect(firstEvent.retainedFee.toString()).to.equal("0");
    letPriceEmaFollowLastTrade(fixture);
    await swapBaseForQuote(fixture, [], 1_000_000, 1);
    trackV2Instruction("swap", this.test?.title);
    // The measured swap below repeats these bytes in the same slot.
    svm.expireBlockhash();
    const afterArmingSwap = svm.getAccount(fixture.market);
    expect(afterArmingSwap).to.not.equal(null);
    const armedDecoded = accountCoder.decode(
      "Market",
      Buffer.from(afterArmingSwap!.data)
    ) as any;
    expect(armedDecoded.amm.retain_dynamic_surcharge).to.equal(true);
    expect(armedDecoded.amm.deferred_controller_target.kind).to.equal(2);
    expect(armedDecoded.amm.retention_required_nad.gt(new BN(0))).to.equal(true);
    const custodyBefore = armedDecoded.base_side.fees.swap_fee_custody_balance;
    const bucketBefore = armedDecoded.base_side.reserves.protected_recenter_reserve;

    const preview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({
            exactAssetIn: new BN(1_000_000),
          })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewSwap", this.test?.title);

    expect(preview.retentionActive).to.equal(true);
    expect(preview.dynamicSurchargeDebit.toNumber()).to.be.greaterThan(0);
    expect(preview.retainedSurcharge.toString()).to.equal(
      preview.dynamicSurchargeDebit.toString()
    );
    expect(preview.distributedSurchargeDebit.toNumber()).to.equal(0);
    expect(preview.claimableFeeDebit.toString()).to.equal(
      preview.baseFeeDebit.toString()
    );
    expect(preview.reserveInputCredit.toString()).to.equal(
      preview.amountInForQuote.add(preview.retainedSurcharge).toString()
    );

    const retainedMeasurement = await swapBaseForQuote(fixture, [], 1_000_000, 1);
    recordSwapComputeScenario("retained_surcharge", retainedMeasurement);
    await expectSwapMarketState(cpiEvent(retainedMeasurement.transaction, "swapExecuted"), fixture.market);
    trackV2Instruction("swap", this.test?.title);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(
      BigInt(decoded.base_side.fees.swap_fee_custody_balance.toString()) -
        BigInt(custodyBefore.toString())
    ).to.equal(BigInt(preview.claimableFeeCredit.toString()));
    const reserveVault = await getAccount(connection as any, fixture.baseReserveVault);
    expect(reserveVault.amount).to.equal(
      BigInt(decoded.base_side.reserves.cash_reserve.toString()) +
        BigInt(decoded.base_side.fees.swap_fee_custody_balance.toString()) +
        BigInt(decoded.base_side.reserves.protected_recenter_reserve.toString())
    );
    expect(
      decoded.base_side.reserves.protected_recenter_reserve.sub(bucketBefore).toString()
    ).to.equal(preview.retainedSurcharge.toString());
    expect(decoded.amm.curve_depth_per_share_nad.toString()).to.equal(
      decoded.amm.protected_floor_per_share_nad.toString()
    );
    expect(decoded.amm.retention_target_stale).to.equal(true);
  });

  it("executes the valid wide-domain CPMM u128 divergence path below the SBF ceiling", async function () {
    const config = marketConfig();
    config.swapFeeBps = 0;
    config.divergenceFeeShareCapBps = 5_000;
    config.amm.divergenceFeeCoefficientNad = new BN("100000000000");
    const fixture = await addBalancedLiquidity(80, config, {
      baseDeposit: 10_000_000_000_000,
      quoteDeposit: 20_000_000_000_000,
      minSrlp: 1,
      baseMint: 6_000_000_000_000_000,
      quoteMint: 50_000_000_000_000,
    }, 0);
    const grossInput = new BN("5000000000000000");
    const preview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: grossInput })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    const hardFeeLimit = grossInput.divn(2);
    expect(preview.divergenceSurchargeDebit.gt(new BN(0))).to.equal(true);
    expect(preview.dynamicSurchargeDebit.toString()).to.equal(
      preview.divergenceSurchargeDebit.toString()
    );
    expect(preview.totalFeeDebit.lte(hardFeeLimit)).to.equal(true);
    expect(preview.amountInForQuote.gte(grossInput.sub(hardFeeLimit))).to.equal(true);
    expect(preview.amountInForQuote.add(preview.totalFeeDebit).toString()).to.equal(
      grossInput.toString()
    );

    const submittedPreviewTx = await program.methods
      .previewSwap({ exactAssetIn: grossInput })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        assetInMint: fixture.baseMint,
        assetOutMint: fixture.quoteMint,
      })
      .transaction();
    await connection.sendTransaction(submittedPreviewTx, [payer]);
    trackV2Instruction("previewSwap", this.test?.title);

    await swapBaseForQuote(fixture, [], 5_000_000_000_000_000, 1);
    trackV2Instruction("swap", this.test?.title);
  });

  it("measures a decaying-volatility surcharge swap path", async function () {
    const config = marketConfig();
    config.swapFeeBps = 0;
    config.volatilityFeeShareCapBps = 5_000;
    config.amm.volatilityShockCapNad = new BN("1000000000");
    config.amm.volatilityCapNad = new BN("1000000000");
    config.amm.volatilityFeeCoefficientNad = new BN("100000000000");
    const fixture = await addBalancedLiquidity(96, config, {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });

    await swapBaseForQuote(fixture, [], 10_000_000, 1);
    const armedAccount = svm.getAccount(fixture.market);
    expect(armedAccount).to.not.equal(null);
    const armed = accountCoder.decode("Market", Buffer.from(armedAccount!.data)) as any;
    expect(armed.amm.volatility_accumulator_nad.gt(new BN(0))).to.equal(true);

    // Decay is slot-driven. Advance the clock and explicitly rotate the
    // LiteSVM blockhash because the two swap transactions are otherwise
    // byte-identical.
    svm.warpToSlot(svm.getClock().slot + 1n);
    svm.expireBlockhash();

    const preview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(10_000_000) })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    expect(preview.volatilitySurchargeDebit.gt(new BN(0))).to.equal(true);

    const volatilityMeasurement = await swapBaseForQuote(fixture, [], 10_000_000, 1);
    recordSwapComputeScenario(
      "dynamic_fee_volatility_stress",
      volatilityMeasurement
    );
  });

  it("executes wide divergence paths with CPMM distribution and concentrated retention", async function () {
    const concentratedConfig = marketConfig();
    concentratedConfig.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    concentratedConfig.divergenceFeeShareCapBps = 5_000 - MIN_CONCENTRATED_SWAP_FEE_BPS;
    concentratedConfig.amm.peakAmplificationNad = new BN("4000000000");
    concentratedConfig.amm.coreHalfWidthBps = 100;
    concentratedConfig.amm.fadeWidthBps = 400;
    concentratedConfig.amm.divergenceFeeCoefficientNad = new BN("100000000000");
    const amounts = {
      baseDeposit: 1_000_000_000_000_000n,
      quoteDeposit: 1_000_000_000_000n,
      minSrlp: 1n,
      baseMint: 1_500_000_000_000_000n,
      quoteMint: 2_000_000_000_000n,
    };
    const grossInput = 100_000_000_000_000n;
    const retainedGrossInput = grossInput - 1n;

    // Nine-decimal mints keep each normalized common-coordinate reserve
    // inside the bounded u64/Q48 concentrated domain while the reserve
    // product still exceeds u128, exercising the intended wide-product path.
    const distributedConfig = {...concentratedConfig, amm: {...concentratedConfig.amm,
      peakAmplificationNad: new BN(1_000_000_000), coreHalfWidthBps: 0, fadeWidthBps: 0}};
    const distributed = await addBalancedLiquidity(81, distributedConfig, amounts, 9);
    const distributedPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(grossInput.toString()) })
          .accounts({
            market: distributed.market,
            futarchyAuthority,
            assetInMint: distributed.baseMint,
            assetOutMint: distributed.quoteMint,
          })
          .transaction()
      )
    ) as any;
    expect(distributedPreview.amountInForQuote.toNumber()).to.be.greaterThan(0);
    expect(distributedPreview.dynamicSurchargeDebit.toNumber()).to.be.greaterThan(0);
    expect(distributedPreview.retentionActive).to.equal(false);
    await swapBaseForQuote(distributed, [], grossInput, 1);
    trackV2Instruction("swap", this.test?.title);

    const retainedConfig = marketConfig();
    retainedConfig.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    retainedConfig.divergenceFeeShareCapBps = 5_000 - MIN_CONCENTRATED_SWAP_FEE_BPS;
    retainedConfig.amm.peakAmplificationNad = new BN("4000000000");
    retainedConfig.amm.coreHalfWidthBps = 100;
    retainedConfig.amm.fadeWidthBps = 400;
    retainedConfig.amm.divergenceFeeCoefficientNad = new BN("100000000000");
    retainedConfig.amm.adjustmentStepNad = new BN("1000");
    const retained = await addBalancedLiquidity(82, retainedConfig, amounts, 9);
    await swapBaseForQuote(retained, [], grossInput, 1);
    trackV2Instruction("swap", this.test?.title);
    const afterFirst = svm.getAccount(retained.market);
    expect(afterFirst).to.not.equal(null);
    const decodedAfterFirst = accountCoder.decode(
      "Market",
      Buffer.from(afterFirst!.data)
    ) as any;
    expect(decodedAfterFirst.amm.retain_dynamic_surcharge).to.equal(true);
    // The first swap left the price far off center. With the EMA following
    // it, the next quote values a pending center move and retains for it.
    letPriceEmaFollowLastTrade(retained);

    const retainedPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(retainedGrossInput.toString()) })
          .accounts({
            market: retained.market,
            futarchyAuthority,
            assetInMint: retained.baseMint,
            assetOutMint: retained.quoteMint,
          })
          .transaction()
      )
    ) as any;
    expect(retainedPreview.amountInForQuote.toNumber()).to.be.greaterThan(0);
    expect(retainedPreview.dynamicSurchargeDebit.toNumber()).to.be.greaterThan(0);
    expect(retainedPreview.retentionActive).to.equal(true);
    expect(retainedPreview.retainedSurcharge.toString()).to.equal(
      retainedPreview.dynamicSurchargeDebit.toString()
    );
    await swapBaseForQuote(retained, [], retainedGrossInput, 1);
    trackV2Instruction("swap", this.test?.title);
  });

  it("keeps hard-capped divergence executable in both fee routes and rolls back an exhausted atom", async function () {
    const configFor = (retained: boolean) => {
      const config = marketConfig();
      config.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
      config.divergenceFeeShareCapBps = 5_000 - MIN_CONCENTRATED_SWAP_FEE_BPS;
      config.amm.peakAmplificationNad = new BN("4000000000");
      config.amm.coreHalfWidthBps = 100;
      config.amm.fadeWidthBps = 400;
      config.amm.divergenceFeeCoefficientNad = new BN("100000000000");
      if (!retained) {
        config.amm.peakAmplificationNad = new BN(1_000_000_000);
        config.amm.coreHalfWidthBps = 0; config.amm.fadeWidthBps = 0;
      }
      if (retained) {
        config.amm.adjustmentStepNad = new BN("1000");
      }
      return config;
    };
    const grossInput = 2_000_000_000_000n;
    const amounts = {
      baseDeposit: 100_000_000n,
      quoteDeposit: 100_000_000n,
      minSrlp: 1n,
      baseMint: grossInput + 200_000_000n,
      quoteMint: 200_000_000n,
    };
    const assertExtremePreview = (preview: any, retained: boolean) => {
      const sharePpm = preview.divergenceSurchargeDebit
        .mul(new BN(1_000_000))
        .div(new BN(grossInput.toString()));
      expect(sharePpm.gte(new BN(499_000))).to.equal(true);
      expect(sharePpm.lte(new BN(500_000))).to.equal(true);
      expect(preview.totalFeeDebit.lte(new BN((grossInput / 2n).toString()))).to.equal(true);
      expect(preview.amountInForQuote.gte(new BN(((grossInput + 1n) / 2n).toString()))).to.equal(true);
      expect(preview.amountInForQuote.gt(new BN(0))).to.equal(true);
      expect(preview.retentionActive).to.equal(retained);
      if (retained) {
        expect(preview.retainedSurcharge.toString()).to.equal(
          preview.dynamicSurchargeDebit.toString()
        );
      } else {
        expect(preview.retainedSurcharge.toNumber()).to.equal(0);
      }
    };

    const distributed = await addBalancedLiquidity(91, configFor(false), amounts, 6);
    const distributedPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(grossInput.toString()) })
          .accounts({
            market: distributed.market,
            futarchyAuthority,
            assetInMint: distributed.baseMint,
            assetOutMint: distributed.quoteMint,
          })
          .transaction()
      )
    ) as any;
    assertExtremePreview(distributedPreview, false);
    const divergenceMeasurement = await swapBaseForQuote(distributed, [], grossInput, 1);
    recordSwapComputeScenario(
      "dynamic_fee_divergence_stress",
      divergenceMeasurement
    );
    trackV2Instruction("swap", this.test?.title);

    const retained = await addBalancedLiquidity(92, configFor(true), amounts, 6);
    await swapBaseForQuote(retained, [], 1_000_000, 1);
    trackV2Instruction("swap", this.test?.title);
    const armedAccount = svm.getAccount(retained.market);
    expect(armedAccount).to.not.equal(null);
    const armed = accountCoder.decode("Market", Buffer.from(armedAccount!.data)) as any;
    expect(armed.amm.retain_dynamic_surcharge).to.equal(true);
    // Retention needs a pending center move: the EMA follows the off-center
    // price, so the extreme quote values a move and retains for it.
    letPriceEmaFollowLastTrade(retained);

    const retainedPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(grossInput.toString()) })
          .accounts({
            market: retained.market,
            futarchyAuthority,
            assetInMint: retained.baseMint,
            assetOutMint: retained.quoteMint,
          })
          .transaction()
      )
    ) as any;
    assertExtremePreview(retainedPreview, true);
    await swapBaseForQuote(retained, [], grossInput, 1);
    trackV2Instruction("swap", this.test?.title);

    const marketBefore = svm.getAccount(retained.market);
    expect(marketBefore).to.not.equal(null);
    const [baseVaultBefore, quoteVaultBefore, ownerBaseBefore, ownerQuoteBefore] =
      await Promise.all([
        getAccount(connection as any, retained.baseReserveVault),
        getAccount(connection as any, retained.quoteReserveVault),
        getAccount(connection as any, retained.ownerBaseAccount),
        getAccount(connection as any, retained.ownerQuoteAccount),
      ]);
    let rejection: unknown;
    try {
      await swapBaseForQuote(retained, [], 1, 1);
    } catch (error) {
      rejection = error;
    }
    expect(rejection).to.not.equal(undefined);
    expect(String(rejection)).to.include("InsufficientOutputAmount");

    const marketAfter = svm.getAccount(retained.market);
    expect(marketAfter).to.not.equal(null);
    const [baseVaultAfter, quoteVaultAfter, ownerBaseAfter, ownerQuoteAfter] =
      await Promise.all([
        getAccount(connection as any, retained.baseReserveVault),
        getAccount(connection as any, retained.quoteReserveVault),
        getAccount(connection as any, retained.ownerBaseAccount),
        getAccount(connection as any, retained.ownerQuoteAccount),
      ]);
    expect(Buffer.from(marketAfter!.data).equals(Buffer.from(marketBefore!.data))).to.equal(true);
    expect(baseVaultAfter.amount).to.equal(baseVaultBefore.amount);
    expect(quoteVaultAfter.amount).to.equal(quoteVaultBefore.amount);
    expect(ownerBaseAfter.amount).to.equal(ownerBaseBefore.amount);
    expect(ownerQuoteAfter.amount).to.equal(ownerQuoteBefore.amount);
  });

  it("rejects the same zero post-retention mark in preview and execution without mutation", async function () {
    const config = marketConfig();
    config.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    config.amm.divergenceFeeCoefficientNad = new BN("100000000000");
    config.amm.adjustmentStepNad = new BN("1000");
    // About 7e12 base tokens into a 100/100 pool: the mark falls below 1e-18,
    // under one unit at PRICE_SCALE, so it is zero.
    const grossInput = 7_000_000_000_000_000_000n;
    const fixture = await addBalancedLiquidity(93, config, {
      baseDeposit: 100_000_000n,
      quoteDeposit: 100_000_000n,
      minSrlp: 1n,
      baseMint: grossInput + 200_000_000n,
      quoteMint: 200_000_000n,
    }, 6);
    await swapBaseForQuote(fixture, [], 1_000_000, 1);
    trackV2Instruction("swap", this.test?.title);
    const armedAccount = svm.getAccount(fixture.market);
    expect(armedAccount).to.not.equal(null);
    const armed = accountCoder.decode("Market", Buffer.from(armedAccount!.data)) as any;
    expect(armed.amm.retain_dynamic_surcharge).to.equal(true);
    // Keep the rejected quote on the retention route: with the EMA following
    // the off-center price, it values a pending center move first.
    letPriceEmaFollowLastTrade(fixture);

    const marketBefore = svm.getAccount(fixture.market);
    expect(marketBefore).to.not.equal(null);
    const [baseVaultBefore, quoteVaultBefore, ownerBaseBefore, ownerQuoteBefore] =
      await Promise.all([
        getAccount(connection as any, fixture.baseReserveVault),
        getAccount(connection as any, fixture.quoteReserveVault),
        getAccount(connection as any, fixture.ownerBaseAccount),
        getAccount(connection as any, fixture.ownerQuoteAccount),
      ]);
    let previewRejection: unknown;
    try {
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(grossInput.toString()) })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      );
    } catch (error) {
      previewRejection = error;
    }
    expect(previewRejection).to.not.equal(undefined);
    expect(String(previewRejection)).to.include("InvalidSettlementPrice");

    let executionRejection: unknown;
    try {
      await swapBaseForQuote(fixture, [], grossInput, 1);
    } catch (error) {
      executionRejection = error;
    }
    expect(executionRejection).to.not.equal(undefined);
    expect(String(executionRejection)).to.include("InvalidSettlementPrice");

    const marketAfter = svm.getAccount(fixture.market);
    expect(marketAfter).to.not.equal(null);
    const [baseVaultAfter, quoteVaultAfter, ownerBaseAfter, ownerQuoteAfter] =
      await Promise.all([
        getAccount(connection as any, fixture.baseReserveVault),
        getAccount(connection as any, fixture.quoteReserveVault),
        getAccount(connection as any, fixture.ownerBaseAccount),
        getAccount(connection as any, fixture.ownerQuoteAccount),
      ]);
    expect(Buffer.from(marketAfter!.data).equals(Buffer.from(marketBefore!.data))).to.equal(true);
    expect(baseVaultAfter.amount).to.equal(baseVaultBefore.amount);
    expect(quoteVaultAfter.amount).to.equal(quoteVaultBefore.amount);
    expect(ownerBaseAfter.amount).to.equal(ownerBaseBefore.amount);
    expect(ownerQuoteAfter.amount).to.equal(ownerQuoteBefore.amount);
  });

  it("executes a fully funded concentrated recenter below the SBF compute ceiling", async function () {
    const config = marketConfig();
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    config.amm.adjustmentStepNad = new BN("1000");
    config.amm.divergenceFeeCoefficientNad = new BN("10000000000");
    const fixture = await addBalancedLiquidity(77, config, {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });

    await swapBaseForQuote(fixture, [], 5_000_000, 1);
    const accountBefore = svm.getAccount(fixture.market);
    expect(accountBefore).to.not.equal(null);
    const funded = accountCoder.decode(
      "Market",
      Buffer.from(accountBefore!.data)
    ) as any;
    expect(funded.amm.retention_target_stale).to.equal(true);
    expect(funded.amm.retention_hard_cap_nad.gt(new BN(0))).to.equal(true);

    // Fixture-only funding isolates the recenter compute path. Production can
    // create this same protected surplus only through retained surcharge.
    funded.amm.protected_floor_per_share_nad =
      funded.amm.curve_depth_per_share_nad.sub(funded.amm.retention_hard_cap_nad);
    funded.amm.price_ema_e18 = funded.amm.last_trade_price_e18;
    funded.amm.retention_target_stale = true;
    // Anchor's generic account encoder allocates only 1,000 bytes internally;
    // Market is intentionally larger, so encode through its generated layout.
    const marketLayout = (accountCoder as any).accountLayouts.get("Market");
    const marketBody = Buffer.alloc(accountBefore!.data.length - 8);
    const marketBodyLength = marketLayout.layout.encode(funded, marketBody);
    const fundedData = Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"),
      marketBody.subarray(0, marketBodyLength),
    ]);
    expect(fundedData.length).to.equal(accountBefore!.data.length);
    svm.setAccount(fixture.market, {
      ...accountBefore!,
      data: new Uint8Array(fundedData),
    });
    const recenterSlot = BigInt(
      funded.amm.last_observation_slot.add(new BN(1)).toString()
    );
    svm.warpToSlot(recenterSlot);

    const oldCenter = funded.amm.center_price_e18;
    const beforeRejectedProbe = svm.getAccount(fixture.market);
    expect(beforeRejectedProbe).to.not.equal(null);
    let rejectedForSlippage = false;
    try {
      await swapBaseForQuote(fixture, [], 1_000_000, 500_000_000);
    } catch {
      rejectedForSlippage = true;
    }
    expect(rejectedForSlippage).to.equal(true);
    const afterRejectedProbe = svm.getAccount(fixture.market);
    expect(afterRejectedProbe).to.not.equal(null);
    expect(Buffer.from(afterRejectedProbe!.data)).to.deep.equal(
      Buffer.from(beforeRejectedProbe!.data)
    );

    const beforeRecenterSpot = decodePreviewMarketReturnData(
      await simulateReturnData(await program.methods.previewMarket().accounts({ market: fixture.market }).transaction())
    ) as any;
    const recenterPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods.previewSwap({ exactAssetIn: new BN(1_000_000) }).accounts({
          market: fixture.market,
          futarchyAuthority,
          assetInMint: fixture.baseMint,
          assetOutMint: fixture.quoteMint,
        }).transaction()
      )
    ) as any;
    const recenterMeasurement = await swapBaseForQuote(fixture, [], 1_000_000, 1);
    recordSwapComputeScenario("controller_due_recenter", recenterMeasurement);
    const recenterEvent = cpiEvent(recenterMeasurement.transaction, "swapExecuted");
    await expectSwapMarketState(recenterEvent, fixture.market);
    expect(recenterEvent.startPriceE18.toString()).to.equal(recenterPreview.startPriceE18.toString());
    expect(recenterEvent.startPriceE18.toString()).to.not.equal(beforeRecenterSpot.base.spotPriceE18.toString());
    trackV2Instruction("swap", this.test?.title);

    const accountAfter = svm.getAccount(fixture.market);
    expect(accountAfter).to.not.equal(null);
    const recentered = accountCoder.decode(
      "Market",
      Buffer.from(accountAfter!.data)
    ) as any;
    expect(recentered.amm.center_price_e18.eq(oldCenter)).to.equal(false);
    expect(recentered.amm.last_adjustment_slot.toString()).to.equal(
      recenterSlot.toString()
    );
    expect(recentered.last_marginal_observation_e18.gt(new BN(0))).to.equal(true);
    // Ordinary swaps deliberately do not rebuild lending risk. The executable
    // curve advances and records its marginal observation; a later
    // risk-sensitive instruction materializes the exact snapshot.
    expect(recentered.curve_revision.gt(recentered.risk_revision)).to.equal(true);
  });

  it("executes a funded concentrated recenter with both hLPs below the SBF compute ceiling", async function () {
    const config = marketConfig();
    config.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.divergenceFeeShareCapBps = 5_000 - MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    config.amm.adjustmentStepNad = new BN("1000");
    config.amm.divergenceFeeCoefficientNad = new BN("100000000000");
    const fixture = await addBalancedLiquidity(79, config, {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });
    await openBaseHedge(fixture, 10_000_000);
    await openQuoteHedge(fixture, 20_000_000);
    trackV2Instruction("depositSingleSided", this.test?.title);

    const hLpAccounts = hlpSwapAccounts(fixture);
    await swapBaseForQuote(fixture, hLpAccounts, 35_000_001, 1);
    // The first outward swap moves the price off center. Once the EMA follows
    // it, the second swap values a center move the empty bucket cannot fund
    // and pays its surcharge into the custody-backed, non-quoteable Base
    // bucket.
    letPriceEmaFollowLastTrade(fixture);
    await swapBaseForQuote(fixture, hLpAccounts, 35_000_000, 1);
    const accountBefore = svm.getAccount(fixture.market);
    expect(accountBefore).to.not.equal(null);
    const funded = accountCoder.decode(
      "Market",
      Buffer.from(accountBefore!.data)
    ) as any;
    expect(funded.base_hlp_vault.hlp_supply.gt(new BN(0))).to.equal(true);
    expect(funded.quote_hlp_vault.hlp_supply.gt(new BN(0))).to.equal(true);
    expect(funded.amm.retention_target_stale).to.equal(true);
    expect(funded.amm.retention_hard_cap_nad.gt(new BN(0))).to.equal(true);
    expect(
      funded.base_side.reserves.protected_recenter_reserve.gt(new BN(0))
    ).to.equal(true);
    expect(funded.amm.deferred_controller_target.kind).to.equal(2);
    funded.amm.price_ema_e18 = funded.amm.last_trade_price_e18;
    funded.amm.retention_target_stale = true;
    const marketLayout = (accountCoder as any).accountLayouts.get("Market");
    const marketBody = Buffer.alloc(accountBefore!.data.length - 8);
    const marketBodyLength = marketLayout.layout.encode(funded, marketBody);
    const fundedData = Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"),
      marketBody.subarray(0, marketBodyLength),
    ]);
    expect(fundedData.length).to.equal(accountBefore!.data.length);
    svm.setAccount(fixture.market, {
      ...accountBefore!,
      data: new Uint8Array(fundedData),
    });
    // The next slot is the first in which the controller may value the
    // pending move again.
    const recenterSlot = BigInt(
      funded.amm.last_observation_slot.add(new BN(1)).toString()
    );
    svm.warpToSlot(recenterSlot);

    const oldCenter = funded.amm.center_price_e18;
    const measurement = await swapBaseForQuote(fixture, hLpAccounts, 1_000_000, 1);
    await expectSwapMarketState(cpiEvent(measurement.transaction, "swapExecuted"), fixture.market);
    trackV2Instruction("swap", this.test?.title);

    const accountAfter = svm.getAccount(fixture.market);
    expect(accountAfter).to.not.equal(null);
    const recentered = accountCoder.decode(
      "Market",
      Buffer.from(accountAfter!.data)
    ) as any;
    expect(recentered.amm.center_price_e18.eq(oldCenter)).to.equal(false);
    // The controller consumed the previously funded bucket. The triggering
    // swap may immediately retain a smaller surcharge for the next move.
    expect(
      recentered.base_side.reserves.protected_recenter_reserve.lt(
        funded.base_side.reserves.protected_recenter_reserve
      )
    ).to.equal(true);
    expect(recentered.base_hlp_vault.hlp_supply.gt(new BN(0))).to.equal(true);
    expect(recentered.quote_hlp_vault.hlp_supply.gt(new BN(0))).to.equal(true);
    expect(recentered.last_marginal_observation_e18.gt(new BN(0))).to.equal(true);
    expect(recentered.curve_revision.gt(recentered.risk_revision)).to.equal(true);
  });

  type ResidualFixture = Awaited<ReturnType<typeof addBalancedLiquidity>>;

  function recenterBucketConfig() {
    const config = marketConfig();
    config.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.divergenceFeeShareCapBps = 5_000 - MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    config.amm.adjustmentStepNad = new BN("1000");
    config.amm.divergenceFeeCoefficientNad = new BN("100000000000");
    return config;
  }

  function borrowedLegResiduals(f: ResidualFixture) {
    const m = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    const supply = BigInt(m.base_side.shares.srlp_supply.toString());
    const claim = (reserve: any, shares: any) => BigInt(reserve.toString()) * BigInt(shares.toString()) / supply;
    return [
      claim(m.quote_side.reserves.live_reserve, m.base_hlp_vault.srlp_shares) - BigInt(m.base_hlp_vault.quote_hlp_live_reserve.toString()),
      claim(m.base_side.reserves.live_reserve, m.quote_hlp_vault.srlp_shares) - BigInt(m.quote_hlp_vault.base_hlp_live_reserve.toString()),
    ];
  }

  async function leaveVaultResidual(f: ResidualFixture) {
    const prefix = hlpSwapAccounts(f);
    svm.expireBlockhash();
    await swapQuoteForBase(f, prefix, 2_000_001, 1);
    await swapBaseForQuote(f, prefix, 35_000_001, 1);
    letPriceEmaFollowLastTrade(f);
    await swapBaseForQuote(f, prefix, 35_000_000, 1);
    const tx = await program.methods.addLiquidity({
      baseDepositAmount: new BN(60_000_000), quoteDepositAmount: new BN(120_000_000), minSrlpAmount: new BN(1),
    }).accounts({
      market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
      baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, ownerBaseAccount: f.ownerBaseAccount,
      ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount, futarchyAuthority,
      baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    await connection.sendTransaction(tx, [payer]);
    const residuals = borrowedLegResiduals(f);
    expect(residuals.some(r => r > 3n || r < -3n), residuals.join(",")).to.equal(true);
    letPriceEmaFollowLastTrade(f, true);
  }

  function checkRebuilt(f: ResidualFixture) {
    const residuals = borrowedLegResiduals(f);
    expect(residuals.every(r => r >= -3n && r <= 3n), residuals.join(",")).to.equal(true);
  }

  for (const route of ["compound", "archive"] as const) {
    it("rebuilds both vaults beside a pending residual on junior " + route, async function () {
      const f = await addBalancedLiquidity(83, recenterBucketConfig(), {
        baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1, baseMint: 900_000_000, quoteMint: 900_000_000,
      });
      const sdk = createDuskProgram({ provider: program.provider });
      const tranches = new DuskTranches(sdk);
      const first = await tranches.initialize({ market: f.market, payer: payer.publicKey });
      await connection.sendTransaction(first.transaction, [payer]);
      if (route === "archive") {
        await connection.sendTransaction((await tranches.convert({ market: f.market, owner: payer.publicKey,
          action: { kind: "enter", seniorAmount: 20_000, minimumJunior: 1 } })).transaction, [payer]);
        stageJuniorLoss(f, 10, 200_000_000n);
      }
      await openBaseHedge(f, 10_000_000);
      await openQuoteHedge(f, 20_000_000);
      await leaveVaultResidual(f);
      const before = await sdk.account.market.fetch(f.market);
      const plan = route === "compound" ? await tranches.compoundSeed({ market: f.market })
        : await tranches.initialize({ market: f.market, payer: payer.publicKey });
      const prefix = hlpSwapAccounts(f);
      const bare = new Transaction().add(...plan.transaction.instructions.map(ix => new TransactionInstruction({
        ...ix, keys: ix.keys.filter(meta => !prefix.some(account => account.pubkey.equals(meta.pubkey))),
      })));
      const snapshot = Buffer.from(svm.getAccount(f.market)!.data);
      const error = await connection.sendTransaction(bare, [payer]).then(() => "", String);
      expect(error, error).to.include("HlpRebuildAccountsRequired");
      expect(Buffer.from(svm.getAccount(f.market)!.data).equals(snapshot)).to.equal(true);
      svm.expireBlockhash();
      const tx = await connection.sendTransactionMeasured(plan.transaction, [payer]);
      checkRebuilt(f);
      const after = await sdk.account.market.fetch(f.market);
      if (route === "compound") {
        expect(after.tranches.juniorReserveShares.gt(before.tranches.juniorReserveShares)).to.equal(true);
        expect(after.tranches.generation.eq(before.tranches.generation)).to.equal(true);
      } else {
        expect((await sdk.account.juniorCohort.fetch(first.cohort)).retired).to.equal(true);
        expect(after.tranches.generation.toString()).to.equal("1");
      }
      console.log("    junior " + route + " with residual " + tx.computeUnits + " CU");
    });
  }

  // An srLP entry beside a held recenter bucket pays the bucket's premium to
  // every holder of record, the vaults included, so it leaves each vault a
  // residual until a rebuild. A move without the vaults' srLP accounts is then
  // refused; with them it rebuilds first, and an entry rebuilds after itself.
  it("refuses an srLP move beside a vault residual without the hLP prefix, and rebuilds first with it", async function () {
    const config = recenterBucketConfig();
    const f = await addBalancedLiquidity(83, config, {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 900_000_000,
      quoteMint: 900_000_000,
    });
    await openBaseHedge(f, 10_000_000);
    await openQuoteHedge(f, 20_000_000);
    const prefix = hlpSwapAccounts(f);
    await swapBaseForQuote(f, prefix, 35_000_001, 1);
    letPriceEmaFollowLastTrade(f);
    await swapBaseForQuote(f, prefix, 35_000_000, 1);
    const decode = () => accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(decode().base_side.reserves.protected_recenter_reserve.gt(new BN(0))).to.equal(true);
    // Each vault's claim on its borrowed asset less its recorded leg, atoms.
    const residuals = () => borrowedLegResiduals(f);
    const common = {
      market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
      baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, ownerBaseAccount: f.ownerBaseAccount,
      ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
      baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    };
    const deposit = { baseDepositAmount: new BN(60_000_000), quoteDepositAmount: new BN(120_000_000) };
    const add = () => program.methods.addLiquidity({ ...deposit, minSrlpAmount: new BN(1) })
      .accounts({ ...common, futarchyAuthority, systemProgram: SystemProgram.programId });
    const remove = (srlpAmount: bigint) => program.methods.removeLiquidity({
      srlpAmount: new BN(srlpAmount.toString()), minBaseAmountOut: new BN(0), minQuoteAmountOut: new BN(0),
    }).accounts(common);
    const refused = async (transaction: Transaction) => {
      try { await connection.sendTransaction(transaction, [payer]); } catch (error) { svm.expireBlockhash(); return String(error); }
      return "";
    };
    const srlpBalance = async () => (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;

    // No residual is pending after the swap, so a bare entry passes; beside
    // the bucket it leaves one.
    svm.expireBlockhash();
    const before = await srlpBalance();
    const bareEntry = await connection.sendTransactionMeasured(await add().transaction(), [payer]);
    trackV2Instruction("addLiquidity", this.test?.title);
    const entered = (await srlpBalance()) - before;
    const left = residuals();
    expect(left.some((r) => r > 3n || r < -3n), left.join(",")).to.equal(true);
    expect(await refused(await remove(entered / 2n).transaction())).to.contain("HlpRebuildAccountsRequired");
    expect(await refused(await add().transaction())).to.contain("HlpRebuildAccountsRequired");

    // With the prefix the exit rebuilds the vaults first.
    svm.expireBlockhash();
    const exit = await connection.sendTransactionMeasured(await remove(entered / 2n).remainingAccounts(prefix).transaction(), [payer]);
    trackV2Instruction("removeLiquidity", this.test?.title);
    expect(cpiEvents(exit.transaction).map((event) => event.name)).to.include("hlpRebalanced");
    expect(residuals().every((r) => r >= -3n && r <= 3n), residuals().join(",")).to.equal(true);

    // A prefixed entry beside the bucket rebuilds after itself, and the
    // preview given the prefix quotes it.
    const quoted = decodePreviewAddLiquidityReturnData(await simulateReturnData(await program.methods
      .previewAddLiquidity(deposit)
      .accounts({ market: f.market, baseMint: f.baseMint, quoteMint: f.quoteMint })
      .remainingAccounts(prefix)
      .transaction())) as any;
    svm.expireBlockhash();
    const beforePrefixed = await srlpBalance();
    const entry = await connection.sendTransactionMeasured(await add().remainingAccounts(prefix).transaction(), [payer]);
    trackV2Instruction("addLiquidity", this.test?.title);
    expect(((await srlpBalance()) - beforePrefixed).toString()).to.equal(quoted.srlpAmount.toString());
    expect(cpiEvents(entry.transaction).map((event) => event.name)).to.include("hlpRebalanced");
    expect(residuals().every((r) => r >= -3n && r <= 3n), residuals().join(",")).to.equal(true);
    console.log(`    srLP moves beside a residual: bare entry ${bareEntry.computeUnits.toLocaleString()} CU; exit rebuilding first ${exit.computeUnits.toLocaleString()} CU; entry rebuilding after ${entry.computeUnits.toLocaleString()} CU`);
  });

  // With a funded recenter due, an exit applies it first; an hLP order's
  // trigger makes the same update, so it reads what the exit pays.
  it("prices an hLP order trigger after the recenter its exit applies", async function () {
    const config = marketConfig();
    config.swapFeeBps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.divergenceFeeShareCapBps = 5_000 - MIN_CONCENTRATED_SWAP_FEE_BPS;
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    config.amm.adjustmentStepNad = new BN("1000");
    config.amm.divergenceFeeCoefficientNad = new BN("100000000000");
    const fixture = await addBalancedLiquidity(81, config, {
      baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1, baseMint: 500_000_000, quoteMint: 500_000_000,
    });
    const hedge = await openBaseHedge(fixture, 10_000_000);
    await openQuoteHedge(fixture, 20_000_000);
    const hLpAccounts = hlpSwapAccounts(fixture);
    await swapBaseForQuote(fixture, hLpAccounts, 35_000_001, 1);
    letPriceEmaFollowLastTrade(fixture);
    await swapBaseForQuote(fixture, hLpAccounts, 35_000_000, 1);
    const accountBefore = svm.getAccount(fixture.market)!;
    const funded = accountCoder.decode("Market", Buffer.from(accountBefore.data)) as any;
    expect(funded.amm.deferred_controller_target.kind).to.equal(2);
    funded.amm.price_ema_e18 = funded.amm.last_trade_price_e18;
    funded.amm.retention_target_stale = true;
    const marketLayout = (accountCoder as any).accountLayouts.get("Market");
    const marketBody = Buffer.alloc(accountBefore.data.length - 8);
    const marketBodyLength = marketLayout.layout.encode(funded, marketBody);
    svm.setAccount(fixture.market, {
      ...accountBefore,
      data: new Uint8Array(Buffer.concat([(accountCoder as any).accountDiscriminator("Market"), marketBody.subarray(0, marketBodyLength)])),
    });
    svm.warpToSlot(BigInt(funded.amm.last_observation_slot.add(new BN(1)).toString()));
    svm.expireBlockhash();

    const hlp = (await getAccount(connection as any, hedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount / 2n;
    const nav = BigInt((decodePreviewHlpOrderTriggerReturnData(await simulateReturnData(
      await program.methods.previewHlpOrderTrigger({ targetAsset: 0, hlpAmount: new BN(hlp.toString()) })
        .accounts({ market: fixture.market }).remainingAccounts(hLpAccounts).transaction())) as any).principalNavPerTokenNad.toString());
    trackV2Instruction("previewHlpOrderTrigger", this.test?.title);
    const centerBefore = funded.amm.center_price_e18;
    const before = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount;
    const exit = await program.methods
      .withdrawSingleSided({ hlpAmount: new BN(hlp.toString()), minTargetAmountOut: new BN(1) })
      .accounts({
        market: fixture.market, futarchyAuthority, owner: payer.publicKey,
        baseMint: fixture.baseMint, quoteMint: fixture.quoteMint, srlpMint: fixture.srlpMint, targetHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault, quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount, ownerHlpAccount: hedge.ownerBaseHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount, baseYieldAccount: hedge.baseYieldAccount, quoteYieldAccount: hedge.quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      })
      .remainingAccounts(hLpAccounts)
      .transaction();
    exit.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
    await connection.sendTransaction(exit, [payer]);
    trackV2Instruction("withdrawSingleSided", this.test?.title);
    const after = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    expect(after.amm.center_price_e18.eq(centerBefore)).to.equal(false);
    const received = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount - before;
    const quoted = nav * hlp / 1_000_000_000n;
    expect(received >= quoted && received - quoted <= hlp / 1_000_000_000n + 1n, `${received} vs ${quoted}`).to.equal(true);
  });

  // Reserves whose curve products pass 128 bits: twelve million tokens a side,
  // and a $0.00001 token with $2M of total liquidity. Repeated one-way trades
  // of 2% of the pool make a recenter due on nearly every swap; none may
  // reach the transaction limit, or the market stops trading both ways.
  it("keeps recentering swaps affordable on deep markets", async function () {
    this.timeout(120_000);
    const unit = 1_000_000n;
    let seed = 920;
    for (const [base, quote] of [[12_000_000n, 12_000_000n], [100_000_000_000n, 1_000_000n]]) {
      for (const hlp of [false, true]) {
        const config = marketConfig();
        config.divergenceFeeShareCapBps = 4_970;
        config.amm.peakAmplificationNad = new BN("4000000000");
        config.amm.coreHalfWidthBps = 100;
        config.amm.fadeWidthBps = 400;
        config.amm.divergenceFeeCoefficientNad = new BN("100000000000");
        const fixture = await addBalancedLiquidity(seed++, config, {
          baseDeposit: base * unit, quoteDeposit: quote * unit, minSrlp: 1,
          baseMint: 3n * base * unit, quoteMint: 3n * quote * unit,
        });
        if (hlp) {
          await openBaseHedge(fixture, base * unit / 10n);
          await openQuoteHedge(fixture, quote * unit / 10n);
        }
        const center = () => decodedMarket(fixture.market).amm.center_price_e18.toString();
        let previous = center();
        let recenters = 0;
        for (let i = 0; i < 12; i += 1) {
          svm.warpToSlot(svm.getClock().slot + 40n);
          svm.expireBlockhash();
          const measurement = await swapBaseForQuote(fixture, hlp ? hlpSwapAccounts(fixture) : [], base * unit / 50n, 1);
          recordSwapComputeScenario(hlp ? "deep_recenter_hlp" : "deep_recenter", measurement);
          if (center() !== previous) recenters += 1;
          previous = center();
        }
        trackV2Instruction("swap", this.test?.title);
        expect(recenters >= 8, `${recenters} recenters`).to.equal(true);
      }
    }
  });

  it("keeps spot swaps live when hLP funding interest exceeds spare output cash", async function () {
    const unit = 1_000_000;
    const raw = (value: any) => BigInt(value.toString());
    // A funding payment needs only its protocol share in cash; the 20% markup
    // makes that share a sixth of the payment.
    await updateInterestRevenue(2_000);
    const config = marketConfig();
    config.amm.peakAmplificationNad = new BN(4_000_000_000);
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    const f = await addBalancedLiquidity(276, config, {
      baseDeposit: 1_000_000 * unit, quoteDeposit: 1_000_000 * unit,
      minSrlp: 1, baseMint: 3_000_000 * unit, quoteMint: 3_000_000 * unit,
    });
    await openBaseHedge(f, 20_000 * unit);
    const layout = (accountCoder as any).accountLayouts.get("Market").layout;
    // Lend reserve cash out as a fixed loan with no outstanding public
    // interest, so no vault credit nets the funding, and accrue 1% of hLP
    // funding. Ledger and SPL custody are reduced together.
    const lendCashDown = (cash: bigint) => {
      const account = svm.getAccount(f.market)!;
      const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
      const lent = raw(market.quote_side.reserves.cash_reserve) - cash;
      const principal = raw(market.debt.fixed_quote_principal) + lent;
      const debtBefore = raw(market.debt.fixed_quote_shares) * raw(market.debt.quote_borrow_index_nad) / 1_000_000_000n;
      const shares = principal * 100n / 101n;
      const debt = shares * 1_010_000_000n / 1_000_000_000n;
      market.debt.quote_borrow_index_nad = new BN("1010000000");
      market.debt.fixed_quote_principal = new BN(principal.toString());
      market.debt.fixed_quote_shares = new BN(shares.toString());
      market.protocol_interest_markup_bps = 2_000;
      market.quote_side.reserves.cash_reserve = new BN(cash.toString());
      // Live reserve counts cash plus indexed fixed debt.
      market.quote_side.reserves.live_reserve = new BN((raw(market.quote_side.reserves.live_reserve)
        - lent - debtBefore + debt).toString());
      const body = Buffer.alloc(account.data.length - 8);
      const length = layout.encode(market, body);
      svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length),
      ])) });
      const reserve = svm.getAccount(f.quoteReserveVault)!;
      const reserveData = Buffer.from(reserve.data);
      reserveData.writeBigUInt64LE(reserveData.readBigUInt64LE(64) - lent, 64);
      svm.setAccount(f.quoteReserveVault, { ...reserve, data: new Uint8Array(reserveData) });
    };
    lendCashDown(1_000_000_000n);
    const exactAssetIn = 900 * unit;
    const preview = decodePreviewSwapReturnData(await simulateReturnData(
      await program.methods.previewSwap({ exactAssetIn: new BN(exactAssetIn) }).accounts({
        market: f.market, futarchyAuthority, assetInMint: f.baseMint, assetOutMint: f.quoteMint,
      }).transaction()
    )) as any;
    const before = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    const interestBefore = raw(before.base_hlp_vault.debt_shares) * 101n / 100n - raw(before.base_hlp_vault.debt_principal);
    const protocolShare = interestBefore * 2_000n / 12_000n;
    expect(protocolShare > 2n).to.equal(true);
    // Leave the output plus half the payment's protocol share in cash.
    lendCashDown(raw(preview.amountOut) + protocolShare / 2n);
    const cashBefore = raw((accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any)
      .quote_side.reserves.cash_reserve);
    svm.expireBlockhash();
    const measured = await swapBaseForQuote(f, hlpSwapAccounts(f), exactAssetIn, 1);
    recordSwapComputeScenario("hlp_scarce_cash", measured);
    const executed = cpiEvent(measured.transaction, "swapExecuted");
    const output = BigInt(executed.grossAmountOut.toString());
    const after = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(cashBefore >= output && cashBefore - output < protocolShare,
      `cash ${cashBefore} output ${output} protocol share ${protocolShare}`).to.equal(true);
    // The swap settled the funding: the vault owes its principal alone. The
    // protocol's share took the cash that was left; the rest of it stays with
    // the LPs.
    const interestAfter = raw(after.base_hlp_vault.debt_shares) * 101n / 100n - raw(after.base_hlp_vault.debt_principal);
    expect(interestAfter).to.equal(0n);
    expect(raw(after.quote_side.fees.ledger.funding_recognized)).to.equal(0n);
    expect(raw(after.quote_side.reserves.cash_reserve)).to.equal(0n);
    const settled = cpiEvent(measured.transaction, "borrowInterestPaid");
    expect(settled.interestPaid.toString()).to.equal(interestBefore.toString());
    expect(settled.protocolInterestRevenue.toString()).to.equal((cashBefore - output).toString());
    expect(measured.computeUnits < LITESVM_COMPUTE_UNIT_LIMIT).to.equal(true);
    trackV2Instruction("swap", this.test?.title);
    await resetFutarchyDefaults();
  });

  it("settles public-interest hLP round trips within the transaction budget", async function () {
    this.timeout(120_000);
    const raw = (value: any) => BigInt(value.toString());
    const unit = 1_000_000;
    for (const feeTokens of [false, true]) {
    const assetProgram = feeTokens ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
    for (const amplification of [1, 4]) {
      for (const interestAsset of ["base", "quote"] as const) {
        await updateInterestRevenue(2_000);
        const config = marketConfig();
        config.swapFeeBps = amplification === 1 ? 0 : MIN_CONCENTRATED_SWAP_FEE_BPS;
        config.divergenceFeeShareCapBps = 0;
        config.volatilityFeeShareCapBps = 0;
        config.amm.peakAmplificationNad = new BN(amplification * 1_000_000_000);
        config.amm.coreHalfWidthBps = amplification === 1 ? 0 : 100;
        config.amm.fadeWidthBps = amplification === 1 ? 0 : 400;
        const f = await addBalancedLiquidity(212, config, {
          baseDeposit: 1_000_000 * unit, quoteDeposit: 1_000_000 * unit,
          minSrlp: 1, baseMint: 3_000_000 * unit, quoteMint: 3_000_000 * unit,
        }, 6, assetProgram, feeTokens ? {
          base: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
          quote: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
        } : undefined);
        await openBaseHedge(f, 20_000 * unit);
        await openQuoteHedge(f, 20_000 * unit);
        const debtIsBase = interestAsset === "base";
        const debtMint = debtIsBase ? f.baseMint : f.quoteMint;
        const collateralMint = debtIsBase ? f.quoteMint : f.baseMint;
        const positionId = Keypair.generate().publicKey;
        const borrowPosition = deriveBorrowPositionAddress(f.market, payer.publicKey, positionId)[0];
        await connection.sendTransaction(await program.methods.depositCollateral({
          positionId, depositAmount: new BN(800_000 * unit),
        }).accounts({
          market: f.market, owner: payer.publicKey, assetMint: collateralMint,
          collateralVault: debtIsBase ? f.quoteCollateralVault : f.baseCollateralVault,
          ownerAssetAccount: debtIsBase ? f.ownerQuoteAccount : f.ownerBaseAccount,
          borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        }).transaction(), [payer]);
        await connection.sendTransaction(await program.methods.borrow({
          borrowAmount: new BN(100_000 * unit), minDebtAmountOut: new BN(0),
          minLiquidationCfBps: 0, referrer: null,
        }).accounts({
          market: f.market, futarchyAuthority, owner: payer.publicKey,
          debtAssetMint: debtMint, collateralAssetMint: collateralMint,
          reserveVault: debtIsBase ? f.baseReserveVault : f.quoteReserveVault,
          ownerDebtAccount: debtIsBase ? f.ownerBaseAccount : f.ownerQuoteAccount,
          borrowPosition, referralPartner: null, referralAccrual: null,
          tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        }).transaction(), [payer]);
        // Materialize a deterministic 12.5% accrual on real outstanding public
        // debt. The same index also accrues hLP funding debt; only public
        // interest increases live reserves. Reserve token cash stays unchanged.
        const account = svm.getAccount(f.market)!;
        const accrued = accountCoder.decode("Market", Buffer.from(account.data)) as any;
        const indexField = `${interestAsset}_borrow_index_nad`;
        const publicShares = raw(accrued.debt[`fixed_${interestAsset}_shares`]);
        const oldIndex = raw(accrued.debt[indexField]);
        const newIndex = oldIndex * 9n / 8n;
        const interest = publicShares * newIndex / 1_000_000_000n - publicShares * oldIndex / 1_000_000_000n;
        accrued.debt[indexField] = new BN(newIndex.toString());
        accrued[`${interestAsset}_side`].reserves.live_reserve =
          accrued[`${interestAsset}_side`].reserves.live_reserve.add(new BN(interest.toString()));
        const layout = (accountCoder as any).accountLayouts.get("Market").layout;
        const body = Buffer.alloc(account.data.length - 8);
        const size = layout.encode(accrued, body);
        svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
          (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, size),
        ])) });
        expect(interest).to.equal(BigInt(12_500 * unit));
        // First settle the real funding accrual (and any one-time recovery
        // incentive). Round trips below must not repeatedly recreate value.
        const fundingSettlement = await swapBaseForQuote(f, hlpSwapAccounts(f), 1_000 * unit, 1);
        if (!feeTokens) recordSwapComputeScenario(amplification === 1 ? "public_interest_hlp_cpmm" : "public_interest_hlp_concentrated", fundingSettlement);
        for (const input of ["base", "quote"] as const) {
          const inputAccount = input === "base" ? f.ownerBaseAccount : f.ownerQuoteAccount;
          const before = (await getAccount(connection as any, inputAccount, undefined, assetProgram)).amount;
          const amountIn = 10_000 * unit;
          const preview = decodePreviewSwapReturnData(await simulateReturnData(
            await program.methods.previewSwap({ exactAssetIn: new BN(amountIn) }).accounts({
              market: f.market, futarchyAuthority,
              assetInMint: input === "base" ? f.baseMint : f.quoteMint,
              assetOutMint: input === "base" ? f.quoteMint : f.baseMint,
            }).transaction()
          )) as any;
          const first = input === "base"
            ? await swapBaseForQuote(f, hlpSwapAccounts(f), amountIn, 1)
            : await swapQuoteForBase(f, hlpSwapAccounts(f), amountIn, 1);
          const event = cpiEvent(first.transaction, "swapExecuted");
          expect(event.amountOut.toString()).to.equal(preview.amountOut.toString());
          await expectSwapMarketState(event, f.market);
          const second = input === "base"
            ? await swapQuoteForBase(f, hlpSwapAccounts(f), event.amountOut.toNumber(), 1)
            : await swapBaseForQuote(f, hlpSwapAccounts(f), event.amountOut.toNumber(), 1);
          const after = (await getAccount(connection as any, inputAccount, undefined, assetProgram)).amount;
          expect(after <= before, `amp=${amplification} interest=${interestAsset} input=${input} delta=${after - before} bonus=${event.hlpRecoveryBonusOutput}`).to.equal(true);
          if (!feeTokens) recordSwapComputeScenario(amplification === 1 ? "public_interest_hlp_cpmm" : "public_interest_hlp_concentrated", first);
          if (!feeTokens) recordSwapComputeScenario(amplification === 1 ? "public_interest_hlp_cpmm" : "public_interest_hlp_concentrated", second);
        }
        // Interest is credited at accrual: every holder harvests its share of
        // the patched accrual from reserve cash with the same helper, and the
        // SDK's index projection gives the exact amount paid.
        const sdk = createDuskProgram({ provider: program.provider as any });
        const yields = new DuskYield(sdk, payer.publicKey);
        const credited = await sdk.account.market.fetch(f.market);
        const creditedLedger = marketInterestLedger(credited, interestAsset);
        expect(creditedLedger.publicRecognized > 0n).to.equal(true);
        expect(creditedLedger.credited > 0n).to.equal(true);
        expect(creditedLedger.deficit).to.equal(0n);
        let projectedTotal = 0n;
        for (const kind of ["srlp", "baseHlp", "quoteHlp"] as const) {
          const lpMint = kind === "srlp" ? f.srlpMint : kind === "baseHlp" ? f.baseHlpMint : f.quoteHlpMint;
          const yieldKey = deriveYieldAccountAddress(f.market, payer.publicKey, lpMint, debtMint, kind === "srlp" ? "srlp" : "hlp")[0];
          const holder = await sdk.account.yieldAccount.fetch(yieldKey);
          const lpBalance = (await getAccount(connection as any,
            getAssociatedTokenAddressSync(lpMint, payer.publicKey, true, TOKEN_2022_PROGRAM_ID), undefined, TOKEN_2022_PROGRAM_ID)).amount;
          const projected = claimableInterest({ yieldAccount: holder, lpBalance,
            growthIndexQ64: interestGrowthIndexQ64({ market: credited, kind, asset: interestAsset }) });
          // A vault whose public credit netted entirely against its funding
          // debt publishes nothing to its holders.
          if (kind !== "srlp" && projected === 0n) continue;
          expect(projected > 0n).to.equal(true);
          const wallet = debtIsBase ? f.ownerBaseAccount : f.ownerQuoteAccount;
          const before = (await getAccount(connection as any, wallet, undefined, assetProgram)).amount;
          const harvest = await yields.buildHarvest({ market: f.market, owner: payer.publicKey, caller: payer.publicKey,
            kind, asset: interestAsset });
          await connection.sendTransaction(harvest.transaction, [payer]);
          trackV2Instruction("harvest", this.test?.title);
          const after = (await getAccount(connection as any, wallet, undefined, assetProgram)).amount;
          const claim = cpiEvent(harvest.transaction, "yieldClaimed");
          expect(raw(claim.interestAmount)).to.equal(projected);
          expect(raw(claim.interestRemaining)).to.equal(0n);
          expect(after - before).to.equal(raw(claim.recipientCredit));
          projectedTotal += projected;
        }
        const harvested = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
        const side = harvested[`${interestAsset}_side`];
        expect(creditedLedger.credited - raw(side.fees.ledger.credited)).to.equal(projectedTotal);
        const reserveVault = debtIsBase ? f.baseReserveVault : f.quoteReserveVault;
        const tokensWithWithheld = async (key: PublicKey) => {
          const account = await getAccount(connection as any, key, undefined, assetProgram);
          return account.amount + (getTransferFeeAmount(account)?.withheldAmount ?? 0n);
        };
        const custodyBefore = await tokensWithWithheld(reserveVault);
        const debtWallet = debtIsBase ? f.ownerBaseAccount : f.ownerQuoteAccount;
        const walletBefore = (await getAccount(connection as any, debtWallet, undefined, assetProgram)).amount;
        const authorityAccount = svm.getAccount(futarchyAuthority)!;
        const authority = accountCoder.decode("FutarchyAuthority", Buffer.from(authorityAccount.data)) as any;
        authority.revenue_share.interest_bps = 6_000; // Applies only after this market closes its old interval.
        svm.setAccount(futarchyAuthority, { ...authorityAccount,
          data: new Uint8Array(await accountCoder.encode("FutarchyAuthority", authority)) });
        const ledgerBefore = marketInterestLedger(await sdk.account.market.fetch(f.market), interestAsset);
        const repay = await program.methods.repay({ repayAmount: new BN(200_000 * unit) }).accounts({
          market: f.market, futarchyAuthority, owner: payer.publicKey,
          debtAssetMint: debtMint, collateralAssetMint: collateralMint,
          reserveVault, ownerDebtAccount: debtIsBase ? f.ownerBaseAccount : f.ownerQuoteAccount,
          borrowPosition, referralPartner: null, referralAccrual: null,
          tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        }).remainingAccounts(hlpSwapAccounts(f)).transaction();
        await connection.sendTransaction(repay, [payer]);
        trackV2Instruction("repay", this.test?.title);
        const repaid = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
        const repaidSide = repaid[`${interestAsset}_side`];
        const feeConfig = getTransferFeeConfig(await getMint(connection as any, debtMint, undefined, assetProgram));
        // The borrower pays only the repayment's own Token-2022 fee: interest
        // cash stays in the reserve vault, so no internal transfer is charged.
        const repayEvent = cpiEvent(repay, "marketDebtUpdated");
        const repayFee = feeConfig ? calculateEpochFee(feeConfig, svm.getClock().epoch, raw(repayEvent.cashDebit)) : 0n;
        expect(repayFee > 0n).to.equal(feeTokens);
        expect(raw(repayEvent.cashDebit) - repayFee).to.equal(raw(repayEvent.cashCredit));
        const interestPaid = cpiEvents(repay).filter((event) => event.name === "borrowInterestPaid"
          && "credit" in event.data.source).map((event) => event.data);
        expect(interestPaid).to.have.length(1);
        const paid = raw(interestPaid[0].interestPaid);
        expect(paid).to.equal(raw(repayEvent.interestPaid));
        expect(paid >= interest).to.equal(true);
        // The protocol is paid its pooled share of outstanding interest, and
        // nothing else leaves cash.
        const protocolPaid = quoteProtocolInterestShare({ interestPaid: paid, ledger: ledgerBefore });
        expect(raw(interestPaid[0].protocolInterestRevenue)).to.equal(protocolPaid);
        const protocolCash = raw(repaidSide.fees.interest_protocol_fee_liability) - raw(side.fees.interest_protocol_fee_liability)
          + raw(repaidSide.fees.interest_buyback_fee_liability) - raw(side.fees.interest_buyback_fee_liability);
        expect(protocolCash).to.equal(protocolPaid);
        expect(raw(repaidSide.fees.ledger.protocol_pending)).to.equal(0n);
        expect(ledgerBefore.protocolUnpaid - raw(repaidSide.fees.ledger.protocol_unpaid)).to.equal(protocolPaid);
        // Repayment leaves the pricing reserve unchanged: live falls by the
        // protocol share, and so does the protocol's unpaid share.
        const curveTerms = (fees: any, reserves: any) => raw(reserves.live_reserve) + raw(fees.ledger.funding_recognized)
          + raw(fees.ledger.deficit) - raw(fees.ledger.credited) - raw(fees.ledger.protocol_unpaid);
        expect(curveTerms(repaidSide.fees, repaidSide.reserves)).to.equal(curveTerms(side.fees, side.reserves));
        const custodyAfter = await tokensWithWithheld(reserveVault);
        const walletAfter = (await getAccount(connection as any, debtWallet, undefined, assetProgram)).amount;
        expect(custodyAfter - custodyBefore).to.equal(walletBefore - walletAfter);
        expect(walletBefore - walletAfter).to.equal(raw(repayEvent.cashDebit));
        expect(raw(repaid.protocol_interest_markup_bps)).to.equal(6_000n);
        // Repayment does not credit holders again: the lane index moved only
        // at accrual.
        expect(raw(repaidSide.fees.interest_growth_index_q64)).to.equal(raw(side.fees.interest_growth_index_q64));
        expect(raw(repaid.debt[`fixed_${interestAsset}_shares`])).to.equal(0n);
        await resetFutarchyDefaults();
      }
    }
    }
  });

  it("measures O(1) concentrated hLP swap", async function () {
    this.timeout(120_000);

    const config = marketConfig();
    config.divergenceFeeShareCapBps = 2_000;
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    config.amm.adjustmentStepNad = new BN("1000000");
    config.amm.divergenceFeeCoefficientNad = new BN("10000000000");
    const fixture = await addBalancedLiquidity(99, config, {
      // Match the locked native six-decimal Spot fixture exactly: 1m/2m
      // ordinary depth, 100k/200k hLP deposits, and a 350k base input.
      baseDeposit: 1_000_000_000_000n,
      quoteDeposit: 2_000_000_000_000n,
      minSrlp: 1,
      baseMint: 2_000_000_000_000n,
      quoteMint: 3_000_000_000_000n,
    });
    await openBaseHedge(fixture, 100_000_000_000);
    await openQuoteHedge(fixture, 200_000_000_000);

    const measurement = await swapBaseForQuote(
      fixture,
      hlpSwapAccounts(fixture),
      350_000_000_000,
      1
    );
    expect(measurement.computeUnits <= 1_350_000n).to.equal(true);
    const settledAccount = svm.getAccount(fixture.market);
    expect(settledAccount).to.not.equal(null);
    const settled = accountCoder.decode("Market", Buffer.from(settledAccount!.data)) as any;
    expect(settled.amm.last_trade_price_e18.toString()).to.equal(
      settled.risk.cached_spot_base_price_e18.toString()
    );
    trackV2Instruction("swap", this.test?.title);
  });

  for (const ageSeconds of [0, 86_400]) {
    it(`settles the SOL/USDC joint shock hLP fixture after ${ageSeconds} seconds`, async function () {
      this.timeout(120_000);
      const raw = (value: any) => BigInt(value.toString());
      const abs = (value: bigint) => value < 0n ? -value : value;
      for (const assetIn of ["base", "quote"] as const) {
        const config = marketConfig();
        config.swapFeeBps = 3;
        config.divergenceFeeShareCapBps = 20;
        config.volatilityFeeShareCapBps = 20;
        config.settlementDivergenceBps = 10_000;
        config.amm.peakAmplificationNad = new BN("5000000000");
        config.amm.coreHalfWidthBps = 100;
        config.amm.fadeWidthBps = 400;
        config.amm.adjustmentStepNad = new BN("1000000");
        config.amm.volatilityShockCapNad = new BN("50000000");
        config.amm.volatilityCapNad = new BN("100000000");
        config.amm.divergenceFeeCoefficientNad = new BN("100000000");
        config.amm.volatilityFeeCoefficientNad = new BN("100000000");
        // $800k ordinary equity at SOL $200, plus $100k in each hLP.
        // Real 9/6-decimal token accounts reproduce the native rounding case.
        const fixture = await addBalancedLiquidity(190, config, {
          baseDeposit: 2_000_000_000_000n,
          quoteDeposit: 400_000_000_000n,
          minSrlp: 1,
          baseMint: 4_000_000_000_000n,
          quoteMint: 800_000_000_000n,
        }, { base: 9, quote: 6 });
        // The fixture opens both vaults at once, past a day of hLP funding.
        rewriteMarket(fixture.market, (market) => { market.hlp_funding_limit.max_daily_bps = 65_535; });
        const baseHedge = await openBaseHedge(fixture, 500_000_000_000);
        const quoteHedge = await openQuoteHedge(fixture, 100_000_000_000);
        const readMarket = () => accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
        const before = readMarket();
        const readBalances = async () => Promise.all([
          fixture.ownerBaseAccount, fixture.baseReserveVault,
          fixture.ownerQuoteAccount, fixture.quoteReserveVault,
        ].map(async address => (await getAccount(connection as any, address)).amount));
        const balancesBefore = await readBalances();
        // Exercise actual slot-based accrual, without editing debt indexes or balances.
        if (ageSeconds > 0) svm.warpToSlot(svm.getClock().slot + BigInt(ageSeconds * 5));
        const exactAssetIn = assetIn === "base" ? 500_000_000 : 100_000_000;
        const preview = decodePreviewSwapReturnData(await simulateReturnData(
          await program.methods.previewSwap({ exactAssetIn: new BN(exactAssetIn) }).accounts({
            market: fixture.market, futarchyAuthority,
            assetInMint: assetIn === "base" ? fixture.baseMint : fixture.quoteMint,
            assetOutMint: assetIn === "base" ? fixture.quoteMint : fixture.baseMint,
          }).transaction()
        )) as any;
        const measurement = assetIn === "base"
          ? await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), exactAssetIn, 1)
          : await swapQuoteForBase(fixture, hlpSwapAccounts(fixture), exactAssetIn, 1);
        recordSwapComputeScenario(ageSeconds === 0 ? "joint_shock_hlp_same_slot" : "joint_shock_hlp_one_day", measurement);
        trackV2Instruction("swap", this.test?.title);
        trackV2Instruction("previewSwap", this.test?.title);
        const event = cpiEvent(measurement.transaction, "swapExecuted");
        expect(event.amountOut.toString()).to.equal(preview.amountOut.toString());
        await expectSwapMarketState(event, fixture.market);
        const after = readMarket();
        const balancesAfter = await readBalances();
        const supply = raw(after.base_side.shares.srlp_supply);
        for (const [sideIndex, side, oppositeVault, beforeVault, index] of [
          [0, after.base_side, after.quote_hlp_vault, before.quote_hlp_vault, after.debt.base_borrow_index_nad],
          [1, after.quote_side, after.base_hlp_vault, before.base_hlp_vault, after.debt.quote_borrow_index_nad],
        ] as const) {
          const offset = sideIndex * 2;
          // All physical tokens remain with the trader or the reserve vault;
          // funding interest is settled without a token transfer.
          expect(balancesAfter.slice(offset, offset + 2).reduce((a, b) => a + b, 0n))
            .to.equal(balancesBefore.slice(offset, offset + 2).reduce((a, b) => a + b, 0n));
          const interest = raw(beforeVault.debt_shares) * raw(index) / 1_000_000_000n - raw(beforeVault.debt_principal);
          expect(ageSeconds === 0 ? interest === 0n : interest > 3n, `interest ${interest}`).to.equal(true);
          // The swap paid the vault's whole funding interest: none remains
          // recognized as outstanding.
          expect(raw(side.fees.ledger.funding_recognized)).to.equal(0n);
          const debt = raw(oppositeVault.debt_shares) * raw(index) / 1_000_000_000n;
          // The vault's srLP claim is on the pricing reserve: live reserve
          // less credited interest and the protocol's unpaid share.
          const ledger = side.fees.ledger;
          const curveReserve = raw(side.reserves.live_reserve) + raw(ledger.funding_recognized) + raw(ledger.deficit)
            - raw(ledger.credited) - raw(ledger.protocol_unpaid);
          const claim = curveReserve * raw(oppositeVault.srlp_shares) / supply;
          expect(abs(claim - debt) <= 3n, `side ${sideIndex} claim ${claim} debt ${debt}`).to.equal(true);
          expect(raw(oppositeVault.debt_principal)).to.equal(debt);
        }
        for (const [vault, address] of [
          [after.base_hlp_vault, baseHedge.hlpSrlpAccount],
          [after.quote_hlp_vault, quoteHedge.hlpSrlpAccount],
        ] as const) {
          expect((await getAccount(connection as any, address, undefined, TOKEN_2022_PROGRAM_ID)).amount)
            .to.equal(raw(vault.srlp_shares));
        }
      }
    });
  }

  it("executes active concentrated hLP spot swaps in both directions", async function () {
    this.timeout(120_000);

    const big = (value: any) => BigInt(value.toString());
    const protocolInterestBooked = (side: any) =>
      big(side.fees.referral_interest_liability) +
      big(side.fees.interest_protocol_fee_liability) +
      big(side.fees.interest_buyback_fee_liability);

    for (const testCase of [
      { seed: 97, assetIn: "quote", exactAssetIn: 15_000_000 },
      { seed: 79, assetIn: "base", exactAssetIn: 35_000_000 },
    ] as const) {
      const config = marketConfig();
      config.amm.peakAmplificationNad = new BN("4000000000");
      config.amm.coreHalfWidthBps = 100;
      config.amm.fadeWidthBps = 400;
      const fixture = await addBalancedLiquidity(testCase.seed, config, {
        // Match the native funding-settlement fixture at 100x scale:
        // 150m/300m ordinary depth plus 10m/20m hLP deposits.
        baseDeposit: 150_000_000,
        quoteDeposit: 300_000_000,
        minSrlp: 1,
        baseMint: 500_000_000,
        quoteMint: 500_000_000,
      });
      const baseHedge = await openBaseHedge(fixture, 10_000_000);
      const quoteHedge = await openQuoteHedge(fixture, 20_000_000);
      trackV2Instruction("depositSingleSided", this.test?.title);

      const marketBeforeAccount = svm.getAccount(fixture.market);
      expect(marketBeforeAccount).to.not.equal(null);
      const marketBefore = accountCoder.decode(
        "Market",
        Buffer.from(marketBeforeAccount!.data)
      ) as any;
      expect(marketBefore.debt.fixed_base_shares.toString()).to.equal("0");
      expect(marketBefore.debt.fixed_quote_shares.toString()).to.equal("0");
      expect(marketBefore.debt.fixed_base_principal.toString()).to.equal("0");
      expect(marketBefore.debt.fixed_quote_principal.toString()).to.equal("0");
      expect(marketBefore.debt.isolated_base_shares.toString()).to.equal("0");
      expect(marketBefore.debt.isolated_quote_shares.toString()).to.equal("0");
      expect(marketBefore.debt.isolated_base_principal.toString()).to.equal("0");
      expect(marketBefore.debt.isolated_quote_principal.toString()).to.equal("0");
      // Accrue a deterministic 10% funding premium without public-borrow
      // interest. hLP funding does not grow live reserves, so changing only
      // these indexes is the exact post-accrual state the swap must settle.
      marketBefore.debt.base_borrow_index_nad = new BN("1100000000");
      marketBefore.debt.quote_borrow_index_nad = new BN("1100000000");
      const marketLayout = (accountCoder as any).accountLayouts.get("Market");
      const marketBody = Buffer.alloc(marketBeforeAccount!.data.length - 8);
      const marketBodyLength = marketLayout.layout.encode(marketBefore, marketBody);
      const accruedMarketData = Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"),
        marketBody.subarray(0, marketBodyLength),
      ]);
      expect(accruedMarketData.length).to.equal(marketBeforeAccount!.data.length);
      svm.setAccount(fixture.market, {
        ...marketBeforeAccount!,
        data: new Uint8Array(accruedMarketData),
      });
      expect(marketBefore.base_hlp_vault.hlp_supply.toString()).to.equal("10000000");
      expect(marketBefore.quote_hlp_vault.hlp_supply.toString()).to.equal("20000000");
      const marketPreview = decodePreviewMarketReturnData(
        await simulateReturnData(
          await program.methods
            .previewMarket()
            .accounts({
              market: fixture.market,
            })
            .transaction()
        )
      ) as any;
      // Branch 2 is the inner concentrated segment for this centered fixture.
      expect(marketPreview.amm.concentratedCurveBranch).to.equal(2);

      // Funding interest is credited to ordinary srLP and junior only. The
      // vaults' own holders receive at most the atom or two of their target a
      // rebuild leaves beyond whole shares, and nothing of the other token.
      const vaultInterest = (market: any) => [market.base_hlp_vault, market.quote_hlp_vault].map((vault: any) =>
        ["base", "quote"].map((asset) =>
          Number((BigInt(vault[`${asset}_interest_growth_index_q64`].toString()) * BigInt(vault.hlp_supply.toString())) >> 64n)
            + Number(vault[`unallocated_${asset}_interest_amount`])));
      const interestBefore = vaultInterest(marketBefore);

      const baseHlpSrlpBefore = await getAccount(
        connection as any,
        baseHedge.hlpSrlpAccount,
        undefined,
        TOKEN_2022_PROGRAM_ID
      );
      const quoteHlpSrlpBefore = await getAccount(
        connection as any,
        quoteHedge.hlpSrlpAccount,
        undefined,
        TOKEN_2022_PROGRAM_ID
      );
      const ownerBaseBefore = await getAccount(connection as any, fixture.ownerBaseAccount);
      const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);
      const assetInMint = testCase.assetIn === "base" ? fixture.baseMint : fixture.quoteMint;
      const assetOutMint = testCase.assetIn === "base" ? fixture.quoteMint : fixture.baseMint;
      const preview = decodePreviewSwapReturnData(
        await simulateReturnData(
          await program.methods
            .previewSwap({ exactAssetIn: new BN(testCase.exactAssetIn) })
            .accounts({
              market: fixture.market,
              futarchyAuthority,
              assetInMint,
              assetOutMint,
            })
            .transaction()
        )
      ) as any;
      trackV2Instruction("previewSwap", this.test?.title);

      const measurement = testCase.assetIn === "base"
        ? await swapBaseForQuote(
            fixture,
            hlpSwapAccounts(fixture),
            testCase.exactAssetIn,
            1
          )
        : await swapQuoteForBase(
            fixture,
            hlpSwapAccounts(fixture),
            testCase.exactAssetIn,
            1
          );
      recordSwapComputeScenario("concentrated_hlp_active", measurement);
      recordSwapComputeScenario("concentrated_hlp_funding_interest", measurement);
      trackV2Instruction("swap", this.test?.title);

      const swapEvent = cpiEvent(measurement.transaction, "swapExecuted");
      await expectSwapMarketState(swapEvent, fixture.market);
      expect(swapEvent.assetInSide).to.equal(testCase.assetIn === "base" ? 0 : 1);
      expect(swapEvent.amountIn.toString()).to.equal(testCase.exactAssetIn.toString());
      expect(swapEvent.amountOut.toString()).to.equal(preview.amountOut.toString());
      expect(swapEvent.amountInAfterFee.toString()).to.equal(
        preview.amountInForQuote.toString()
      );
      expect(swapEvent.baseFee.toString()).to.equal(preview.baseFeeDebit.toString());
      expect(swapEvent.divergenceFee.toString()).to.equal(
        preview.divergenceSurchargeDebit.toString()
      );
      expect(swapEvent.volatilityFee.toString()).to.equal(
        preview.volatilitySurchargeDebit.toString()
      );
      expect(swapEvent.retainedFee.toString()).to.equal(preview.retainedSurcharge.toString());

      const ownerBaseAfter = await getAccount(connection as any, fixture.ownerBaseAccount);
      const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);
      if (testCase.assetIn === "base") {
        expect(ownerBaseBefore.amount - ownerBaseAfter.amount).to.equal(
          BigInt(testCase.exactAssetIn)
        );
        expect(ownerQuoteAfter.amount - ownerQuoteBefore.amount).to.equal(
          BigInt(preview.amountOut.toString())
        );
      } else {
        expect(ownerQuoteBefore.amount - ownerQuoteAfter.amount).to.equal(
          BigInt(testCase.exactAssetIn)
        );
        expect(ownerBaseAfter.amount - ownerBaseBefore.amount).to.equal(
          BigInt(preview.amountOut.toString())
        );
      }

      const marketAfterAccount = svm.getAccount(fixture.market);
      expect(marketAfterAccount).to.not.equal(null);
      const marketAfter = accountCoder.decode(
        "Market",
        Buffer.from(marketAfterAccount!.data)
      ) as any;
      const interestAfter = vaultInterest(marketAfter);
      for (const target of [0, 1]) {
        expect(interestAfter[target][target] - interestBefore[target][target]).to.be.within(0, 2);
        expect(interestAfter[target][1 - target]).to.equal(interestBefore[target][1 - target]);
      }
      const paidEvents = cpiEvents(measurement.transaction)
        .filter((event) => event.name === "borrowInterestPaid")
        .map((event) => event.data);
      expect(paidEvents.length).to.be.greaterThan(0);
      expect(paidEvents.every((event) => "hlp" in event.source)).to.equal(true);
      let fundingPaidTotal = 0n;
      for (const [sideIndex, beforeSide, afterSide, oppositeVault, index] of [
        [0, marketBefore.base_side, marketAfter.base_side, marketAfter.quote_hlp_vault, marketAfter.debt.base_borrow_index_nad],
        [1, marketBefore.quote_side, marketAfter.quote_side, marketAfter.base_hlp_vault, marketAfter.debt.quote_borrow_index_nad],
      ] as const) {
        const sideEvents = paidEvents.filter((event) => event.assetSide === sideIndex);
        const paid = sideEvents.reduce((sum, event) => sum + big(event.interestPaid), 0n);
        const protocol = sideEvents.reduce((sum, event) => sum + big(event.protocolInterestRevenue), 0n);
        fundingPaidTotal += paid;
        // The protocol's share of each payment is booked; nothing else leaves
        // reserve cash, and no referral applies to hLP funding.
        expect(protocolInterestBooked(afterSide) - protocolInterestBooked(beforeSide)).to.equal(protocol);
        expect(afterSide.fees.referral_interest_liability.toString()).to.equal(
          beforeSide.fees.referral_interest_liability.toString()
        );
        expect(big(afterSide.fees.ledger.protocol_pending)).to.equal(0n);
        // Recognized funding matches the vault debt it measures, and the
        // accrual split plus payments balance: f = credited + protocol share, but
        // for the atom or two of its target a vault is left over as interest.
        const outstanding = big(oppositeVault.debt_shares) * big(index) / 1_000_000_000n - big(oppositeVault.debt_principal);
        expect(big(afterSide.fees.ledger.funding_recognized)).to.equal(outstanding > 0n ? outstanding : 0n);
        const recognized = big(afterSide.fees.ledger.funding_recognized) - big(beforeSide.fees.ledger.funding_recognized) + paid;
        const creditedDelta = big(afterSide.fees.ledger.credited) - big(beforeSide.fees.ledger.credited);
        const protocolDelta = big(afterSide.fees.ledger.protocol_unpaid) - big(beforeSide.fees.ledger.protocol_unpaid);
        expect(Number(creditedDelta + protocolDelta + protocol - recognized)).to.be.within(0, 2);
        if (recognized > 0n) {
          expect(big(afterSide.fees.interest_growth_index_q64) > big(beforeSide.fees.interest_growth_index_q64)).to.equal(true);
        }
      }
      expect(fundingPaidTotal > 0n).to.equal(true);
      expect(marketAfter.base_side.reserves.live_reserve.toString()).to.equal(
        swapEvent.baseLiveReserve.toString()
      );
      expect(marketAfter.quote_side.reserves.live_reserve.toString()).to.equal(
        swapEvent.quoteLiveReserve.toString()
      );
      expect(swapEvent.baseLiveReserve.toString()).to.equal(
        (testCase.assetIn === "base"
          ? preview.reserveInLiveReserve
          : preview.reserveOutLiveReserve
        ).toString()
      );
      expect(swapEvent.quoteLiveReserve.toString()).to.equal(
        (testCase.assetIn === "base"
          ? preview.reserveOutLiveReserve
          : preview.reserveInLiveReserve
        ).toString()
      );

      const baseHlpSrlpAfter = await getAccount(
        connection as any,
        baseHedge.hlpSrlpAccount,
        undefined,
        TOKEN_2022_PROGRAM_ID
      );
      const quoteHlpSrlpAfter = await getAccount(
        connection as any,
        quoteHedge.hlpSrlpAccount,
        undefined,
        TOKEN_2022_PROGRAM_ID
      );
      expect(
        baseHlpSrlpAfter.amount !== baseHlpSrlpBefore.amount ||
          quoteHlpSrlpAfter.amount !== quoteHlpSrlpBefore.amount
      ).to.equal(true);
      expect(
        marketAfter.base_hlp_vault.debt_shares.toString() !==
          marketBefore.base_hlp_vault.debt_shares.toString() ||
          marketAfter.quote_hlp_vault.debt_shares.toString() !==
            marketBefore.quote_hlp_vault.debt_shares.toString()
      ).to.equal(true);
      expect(baseHlpSrlpAfter.amount.toString()).to.equal(
        marketAfter.base_hlp_vault.srlp_shares.toString()
      );
      expect(quoteHlpSrlpAfter.amount.toString()).to.equal(
        marketAfter.quote_hlp_vault.srlp_shares.toString()
      );

      const baseReserveVault = await getAccount(connection as any, fixture.baseReserveVault);
      const quoteReserveVault = await getAccount(connection as any, fixture.quoteReserveVault);
      expect(baseReserveVault.amount).to.equal(
        reserveCustody(marketAfter.base_side)
      );
      expect(quoteReserveVault.amount).to.equal(
        reserveCustody(marketAfter.quote_side)
      );
      expect(measurement.computeUnits < LITESVM_COMPUTE_UNIT_LIMIT).to.equal(true);
    }
  });

  // A base hLP vault's paid funding leaves base inventory unpriced. With every
  // fee collected in base, each later spot and leverage trade funds a depth
  // refill step from that remainder: measure each trade, on a native and an
  // oracle-guided market, and check its step moved the remainder.
  it("measures depth refill steps on spot and leverage trades over an unpriced remainder", async function () {
    this.timeout(120_000);
    // The deep markets hold fifteen million base tokens, where curve products
    // pass 128 bits: every trade must still fit the transaction limit.
    for (const [kind, scale] of [["concentrated_hlp", 1], ["oracle_hlp", 1],
      ["concentrated_hlp", 100_000], ["oracle_hlp", 100_000]] as const) {
      const config = marketConfig();
      config.amm.peakAmplificationNad = new BN("4000000000");
      config.amm.coreHalfWidthBps = 100;
      config.amm.fadeWidthBps = 400;
      // Leverage is measured on this market, so every key its address and the
      // position's depend on is fixed.
      const fixedLabel = `depth_refill_${kind}${scale === 1 ? "" : "_deep"}`;
      const oracle = kind === "oracle_hlp" ? normalizedTestOracle(2_500, fixedLabel) : undefined;
      // The test oracle reports 3 quote per base; the native market seeds 2.
      const fixture = await addBalancedLiquidity((kind === "oracle_hlp" ? 911 : 910) + (scale === 1 ? 0 : 2), config, {
        baseDeposit: 150_000_000 * scale,
        quoteDeposit: (oracle ? 450_000_000 : 300_000_000) * scale,
        minSrlp: 1,
        baseMint: 1_000_000_000 * scale,
        quoteMint: 2_000_000_000 * scale,
      }, 6, TOKEN_PROGRAM_ID, await fixedAssetMints(fixedLabel, { base: 6, quote: 6 }),
      oracle ? async (seeded) => oracle.publish(seeded) : undefined, oracle?.policy ?? null);
      const oracleMetas = oracle?.metas ?? [];
      await openBaseHedge(fixture, 10_000_000 * scale, undefined, oracleMetas);
      trackV2Instruction("depositSingleSided", this.test?.title);
      const remaining = [...hlpSwapAccounts(fixture), ...oracleMetas];
      // A 10% funding premium on the vault's quote debt, as for the active
      // concentrated hLP swaps. Everything below runs in this slot, so the
      // report published at creation stays fresh and is never replayed.
      const accrued = svm.getAccount(fixture.market)!;
      const accruedMarket = accountCoder.decode("Market", Buffer.from(accrued.data)) as any;
      accruedMarket.debt.base_borrow_index_nad = new BN("1100000000");
      accruedMarket.debt.quote_borrow_index_nad = new BN("1100000000");
      const accruedBody = Buffer.alloc(accrued.data.length - 8);
      const accruedLength = (accountCoder as any).accountLayouts.get("Market").layout.encode(accruedMarket, accruedBody);
      svm.setAccount(fixture.market, { ...accrued, data: new Uint8Array(Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"), accruedBody.subarray(0, accruedLength),
      ])) });
      const baseRemainder = () => BigInt(
        (accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any)
          .amm.hlp_funding_base_pricing_offset_nad.toString()
      );
      // Oracle-guided instructions run with the oracle compute budget, as the
      // SDK sends them.
      const prepared = (tx: Transaction) => {
        if (oracle) tx.instructions.unshift(...oracleComputeBudgetInstructions(oracle.policy));
        return tx;
      };
      const swap = (assetIn: "base" | "quote", amount: number) => program.methods
        .swap({ exactAssetIn: new BN(amount), minAssetOut: new BN(1) })
        .accounts({
          market: fixture.market,
          futarchyAuthority,
          trader: payer.publicKey,
          assetInMint: assetIn === "base" ? fixture.baseMint : fixture.quoteMint,
          assetOutMint: assetIn === "base" ? fixture.quoteMint : fixture.baseMint,
          reserveInVault: assetIn === "base" ? fixture.baseReserveVault : fixture.quoteReserveVault,
          reserveOutVault: assetIn === "base" ? fixture.quoteReserveVault : fixture.baseReserveVault,
          traderAssetInAccount: assetIn === "base" ? fixture.ownerBaseAccount : fixture.ownerQuoteAccount,
          traderAssetOutAccount: assetIn === "base" ? fixture.ownerQuoteAccount : fixture.ownerBaseAccount,
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .remainingAccounts(remaining)
        .transaction();
      // Fees are paid in the input asset, and only a fee paid in base funds a
      // step on the base remainder: trades that sell base take one. Trades
      // that buy it take none; the funding they settle can only add to it.
      const measure = async (scenario: DepthRefillComputeScenario, tx: Transaction, instruction: string, paysBase = true) => {
        const before = baseRemainder();
        const measurement = await connection.sendTransactionMeasured(prepared(tx), [payer]);
        const after = baseRemainder();
        // The step moves the remainder toward zero and never past it.
        if (paysBase) expect(after > before && after <= 0n, `${scenario}: base remainder ${before} -> ${after}`).to.equal(true);
        else expect(after <= before, `${scenario}: base remainder ${before} -> ${after}`).to.equal(true);
        if (scale === 1) recordDepthRefillComputeScenario(scenario, measurement);
        trackV2Instruction(instruction, this.test?.title);
        console.log(`    ${scenario}${scale === 1 ? "" : " (deep)"}: ${measurement.computeUnits.toLocaleString()} CU`);
      };

      // This trade pays the funding, which leaves base unpriced.
      await connection.sendTransaction(prepared(await swap("quote", 2_000_000 * scale)), [payer]);
      expect(baseRemainder() < 0n, "the paid funding leaves a base remainder").to.equal(true);
      await measure(`refill_spot_${kind}`, await swap("base", 1_000_000 * scale), "swap");

      // Quote debt, base collateral: open, add to, reduce, then close the
      // position in two halves.
      const debtAsset = 1;
      const positionId = fixedKeypair(`${fixedLabel}:position_id`).publicKey;
      const leveragePosition = deriveLeveragePositionAddress(fixture.market, payer.publicKey, positionId)[0];
      const common = {
        market: fixture.market, futarchyAuthority, leveragePosition,
        debtMint: fixture.quoteMint, collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault, collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault: deriveLeverageCollateralVaultAddress(fixture.market, fixture.baseMint)[0],
        referralPartner: null, referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      };
      await measure(`refill_open_leverage_${kind}`, await program.methods.openLeverage({
        positionId, debtAsset, marginAmount: new BN(1_000_000 * scale), multiplierBps: new BN(20_000),
        minCollateralOut: new BN(1), referrer: null, positionOwner: null, limitPriceE18: new BN(0),
      }).accounts({ ...common, owner: payer.publicKey, payer: payer.publicKey, ownerDebtAccount: fixture.ownerQuoteAccount })
        .remainingAccounts(remaining).transaction(), "openLeverage", false);
      await measure(`refill_increase_leverage_${kind}`, await program.methods.increaseLeverage({
        debtAsset, debtAmount: new BN(500_000 * scale), marginAmount: new BN(500_000 * scale), minCollateralOut: new BN(1),
      }).accounts({ ...common, owner: payer.publicKey, positionOwner: payer.publicKey, ownerDebtAccount: fixture.ownerQuoteAccount })
        .remainingAccounts(remaining).transaction(), "increaseLeverage", false);
      const position = () => accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      // A fifth of the collateral repays part of the debt.
      await measure(`refill_decrease_leverage_${kind}`, await program.methods.decreaseLeverage({
        debtAsset, collateralAmount: position().collateral_amount.divn(5), minRepayOut: new BN(1),
        maxSurplusOut: new BN("18446744073709551615"), minSurplusCredit: new BN(0),
      }).accounts({ ...common, positionOwner: payer.publicKey, owner: payer.publicKey, ownerDebtAccount: fixture.ownerQuoteAccount })
        .remainingAccounts(remaining).transaction(), "decreaseLeverage");
      expect(position().debt_shares.isZero(), "the decrease leaves debt to close").to.equal(false);
      const closeAccounts = {
        ...common, positionOwner: payer.publicKey, authority: payer.publicKey, ownerDebtAccount: fixture.ownerQuoteAccount,
        delegateFeeRecipient: null, delegateExecutorAccount: null, leverageDelegation: null, delegatedProgram: null,
      };
      for (const [closeBps, scenario] of [
        [5_000, `refill_partial_close_${kind}`],
        [10_000, `refill_full_close_${kind}`],
      ] as const) {
        await measure(scenario, await program.methods.closeLeverage({ debtAsset, closeBps, minAmountOut: new BN(1) })
          .accounts(closeAccounts).remainingAccounts(remaining).transaction(), "closeLeverage");
      }
      expect(svm.getAccount(leveragePosition)).to.equal(null);
    }
  });

  it("updates Dusk futarchy revenue, recipients, and authority", async function () {
    await initializeFinalMarket(52);
    const futarchyTreasury = Keypair.generate().publicKey;
    const buybacksVault = Keypair.generate().publicKey;
    const replacementTeamTreasury = Keypair.generate().publicKey;

    const updateRevenueTx = await program.methods
      .updateProtocolRevenue({
        swapBps: 4_999,
        interestBps: 250,
        maxReferralInterestShareBps: null,
        protocolAuctionSplit: null,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateRevenueTx, [payer]);
    trackV2Instruction("updateProtocolRevenue", this.test?.title);

    const updateRecipientsTx = await program.methods
      .updateRevenueRecipients({
        futarchyTreasury,
        buybacksVault,
        teamTreasury: replacementTeamTreasury,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateRecipientsTx, [payer]);
    trackV2Instruction("updateRevenueRecipients", this.test?.title);
    // Both rerouted lanes report their new treasury.
    const reroutes = cpiEvents(updateRecipientsTx)
      .filter((event) => event.name === "protocolAuctionRecipientsUpdated")
      .map((event) => [event.data.lane, event.data.treasury.toString()]);
    expect(reroutes).to.deep.equal([
      [0, futarchyTreasury.toString()],
      [1, buybacksVault.toString()],
    ]);

    const updateAuthorityTx = await program.methods
      .updateFutarchyAuthority({
        newAuthority: payer.publicKey,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
      })
      .transaction();
    await connection.sendTransaction(updateAuthorityTx, [payer]);
    trackV2Instruction("updateFutarchyAuthority", this.test?.title);

    const authorityAccount = svm.getAccount(futarchyAuthority);
    expect(authorityAccount).to.not.equal(null);
    const authority = accountCoder.decode(
      "FutarchyAuthority",
      Buffer.from(authorityAccount!.data)
    ) as any;
    expect(authority.revenue_share.swap_bps).to.equal(4_999);
    expect(authority.revenue_share.interest_bps).to.equal(250);
    expect(authority.recipients.futarchy_treasury.toString()).to.equal(
      futarchyTreasury.toString()
    );
    expect(authority.recipients.buybacks_vault.toString()).to.equal(buybacksVault.toString());
    expect(authority.recipients.team_treasury.toString()).to.equal(
      replacementTeamTreasury.toString()
    );
    expect(authority.fee_auction.recipients.treasury.toString()).to.equal(futarchyTreasury.toString());
    expect(authority.buyback_auction.recipients.treasury.toString()).to.equal(buybacksVault.toString());

    await resetFutarchyDefaults();
  });

  it("toggles global and market reduce-only through the emergency signer", async function () {
    const fixture = await addBalancedLiquidity(57);

    const {borrowPosition} = await protectionBorrow(fixture);
    const preview = async () => {
      const stateless = decodePreviewBorrowCapacityReturnData(await simulateReturnData(
        await program.methods.previewBorrowCapacity({collateralAmount: new BN(10_000), projectedBorrowAmount: null})
          .accounts({market: fixture.market, collateralAssetMint: fixture.baseMint, debtAssetMint: fixture.quoteMint})
          .transaction()));
      expect(stateless.reduceOnly).to.equal(true);
      expect(stateless.maxBorrowAmount.isZero() && stateless.projectedDebtAmount.isZero()).to.equal(true);
      const quote = async (change: number) => decodePreviewBorrowPositionCapacityReturnData(await simulateReturnData(
        await program.methods.previewBorrowPositionCapacity({capacityKind: {borrow: {}}, collateralChange: new BN(change),
          projectedBorrowAmount: null}).accounts({market: fixture.market, borrowPosition,
          collateralAssetMint: fixture.baseMint, debtAssetMint: fixture.quoteMint}).transaction()));
      const position = await quote(0);
      expect(position.borrowAllowed).to.equal(false);
      expect(position.projectedBorrowAmount.isZero()).to.equal(true);
      expect(position.projectedDebtAmount.eq(position.existingDebtAmount)).to.equal(true);
      let failure: unknown;
      try { await quote(-1); } catch (error) { failure = error; }
      expect(String(failure)).to.include("ReduceOnlyHasDebt");
    };
    const globalTx = await program.methods
      .setGlobalReduceOnly({
        reduceOnly: true,
      })
      .accounts({
        authoritySigner: FIRST_GUARDIAN,
        futarchyAuthority,
      })
      .transaction();
    await sendTransactionWithUncheckedSigners(globalTx, [payer], [FIRST_GUARDIAN]);
    trackV2Instruction("setGlobalReduceOnly", this.test?.title);

    let authorityAccount = svm.getAccount(futarchyAuthority);
    expect(authorityAccount).to.not.equal(null);
    let authority = accountCoder.decode(
      "FutarchyAuthority",
      Buffer.from(authorityAccount!.data)
    ) as any;
    expect(authority.global_reduce_only).to.equal(true);
    await preview();
    await swapBaseForQuote(fixture, [], 1_000, 1);

    const marketTx = await program.methods
      .setMarketReduceOnly({
        reduceOnly: true,
        withdrawalsPaused: null,
        clearOperatorCap: false,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        authoritySigner: FIRST_GUARDIAN,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await sendTransactionWithUncheckedSigners(marketTx, [payer], [FIRST_GUARDIAN]);
    trackV2Instruction("setMarketReduceOnly", this.test?.title);

    const marketAccount = svm.getAccount(fixture.market);
    expect(marketAccount).to.not.equal(null);
    const decodedMarket = accountCoder.decode("Market", Buffer.from(marketAccount!.data)) as any;
    expect(decodedMarket.reduce_only).to.equal(true);
    await swapBaseForQuote(fixture, [], 1_001, 1);

    await resetFutarchyDefaults();
    authorityAccount = svm.getAccount(futarchyAuthority);
    expect(authorityAccount).to.not.equal(null);
    authority = accountCoder.decode("FutarchyAuthority", Buffer.from(authorityAccount!.data)) as any;
    expect(authority.global_reduce_only).to.equal(false);
    await preview();
    await swapBaseForQuote(fixture, [], 1_002, 1);
  });

  it("caps daily outflow, pauses withdrawals by guardian, and lets the operator cut its cap", async function () {
    const fixture = await addBalancedLiquidity(951);
    standOutflowBalances(fixture.market, 1n);
    const configure = async (outflowCapBps: number) => {
      const tx = await program.methods
        .configureOutflowBreaker({ guardians: [FIRST_GUARDIAN, SECOND_GUARDIAN], outflowCapBps })
        .accounts({ authoritySigner: payer.publicKey, futarchyAuthority })
        .transaction();
      await connection.sendTransaction(tx, [payer]);
    };
    await configure(1_000);
    trackV2Instruction("configureOutflowBreaker", this.test?.title);
    const removeTx = async (srlpAmount: bigint) => program.methods.removeLiquidity({
      srlpAmount: new BN(srlpAmount.toString()),
      minBaseAmountOut: new BN(0),
      minQuoteAmountOut: new BN(0),
    }).accounts({
      market: fixture.market,
      owner: payer.publicKey,
      baseMint: fixture.baseMint,
      quoteMint: fixture.quoteMint,
      srlpMint: fixture.srlpMint,
      baseReserveVault: fixture.baseReserveVault,
      quoteReserveVault: fixture.quoteReserveVault,
      ownerBaseAccount: fixture.ownerBaseAccount,
      ownerQuoteAccount: fixture.ownerQuoteAccount,
      ownerSrlpAccount: fixture.ownerSrlpAccount,
      baseYieldAccount: deriveYieldAccountAddress(fixture.market, payer.publicKey, fixture.srlpMint, fixture.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(fixture.market, payer.publicKey, fixture.srlpMint, fixture.quoteMint, "srlp")[0],
      tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(),
      program: DUSK_PROGRAM_ID,
    }).transaction();
    const failureOf = async (send: () => Promise<unknown>) => {
      let failure: unknown;
      try { await send(); } catch (error) { failure = error; }
      return String(failure);
    };
    const room = async () => {
      const decoded = program.coder.types.decode("previewOutflow", await simulateReturnData(
        await program.methods.previewOutflow().accounts({ market: fixture.market, futarchyAuthority }).transaction())) as any;
      return {
        paused: decoded.withdrawals_paused ?? decoded.withdrawalsPaused,
        base: BigInt((decoded.base_cash ?? decoded.baseCash).toString()),
        quote: BigInt((decoded.quote_cash ?? decoded.quoteCash).toString()),
      };
    };

    // Two days later the floor stands on the deposit: the LP can take about
    // 10% of each side per day, not its whole position.
    svm.warpToSlot(svm.getClock().slot + 864_000n);
    svm.expireBlockhash();
    const srlp = (await getAccount(connection as any, fixture.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    expect(await failureOf(async () => connection.sendTransaction(await removeTx(srlp), [payer]))).to.include("OutflowLimitExceeded");
    // The preview applies the new 10% share before any instruction accrues it.
    const before = await room();
    trackV2Instruction("previewOutflow", this.test?.title);
    const baseReserve = (await getAccount(connection as any, fixture.baseReserveVault)).amount;
    expect(before.paused).to.equal(false);
    expect(before.base > baseReserve / 20n, `room ${before.base} of ${baseReserve}`).to.equal(true);
    expect(before.base < baseReserve / 5n, `room ${before.base} of ${baseReserve}`).to.equal(true);
    await connection.sendTransaction(await removeTx(srlp / 20n), [payer]);
    trackV2Instruction("removeLiquidity", this.test?.title);

    // Any listed guardian pauses; none can unpause; the futarchy authority can.
    const guard = async (signer: PublicKey, withdrawalsPaused: boolean, clearOperatorCap = false) => program.methods
      .setMarketReduceOnly({ reduceOnly: null, withdrawalsPaused, clearOperatorCap })
      .accounts({ market: fixture.market, futarchyAuthority, authoritySigner: signer, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID })
      .transaction();
    await sendTransactionWithUncheckedSigners(await guard(SECOND_GUARDIAN, true), [payer], [SECOND_GUARDIAN]);
    expect((await room()).paused).to.equal(true);
    svm.expireBlockhash();
    expect(await failureOf(async () => connection.sendTransaction(await removeTx(srlp / 100n), [payer]))).to.include("WithdrawalsPaused");
    await swapBaseForQuote(fixture, [], 1_003, 1);
    await sendTransactionWithUncheckedSigners(await guard(FIRST_GUARDIAN, false), [payer], [FIRST_GUARDIAN]);
    expect((await room()).paused).to.equal(true);
    await connection.sendTransaction(await guard(payer.publicKey, false), [payer]);
    expect((await room()).paused).to.equal(false);

    // The futarchy authority replaces the whole list: 1 to 5 distinct keys,
    // none the default key. A replaced guardian loses its power at once.
    const listTx = (guardians: PublicKey[]) => program.methods
      .configureOutflowBreaker({ guardians, outflowCapBps: 1_000 })
      .accounts({ authoritySigner: payer.publicKey, futarchyAuthority })
      .transaction();
    for (const invalid of [
      [],
      [SECOND_GUARDIAN, SECOND_GUARDIAN],
      [SECOND_GUARDIAN, PublicKey.default],
      Array.from({ length: 6 }, () => Keypair.generate().publicKey),
    ]) {
      svm.expireBlockhash();
      expect(await failureOf(async () => connection.sendTransaction(await listTx(invalid), [payer]))).to.include("InvalidGuardianList");
    }
    svm.expireBlockhash();
    await connection.sendTransaction(await listTx([SECOND_GUARDIAN]), [payer]);
    svm.expireBlockhash();
    expect(await failureOf(async () => sendTransactionWithUncheckedSigners(await guard(FIRST_GUARDIAN, true), [payer], [FIRST_GUARDIAN])))
      .to.include("InvalidGuardian").and.not.include("InvalidGuardianList");
    expect((await room()).paused).to.equal(false);

    // The operator cuts its base cap at once (never below 5% of the floor)
    // and may not raise it that way; the futarchy authority clears it.
    const uncut = (await room()).base;
    const lower = async (baseAmount: number | null) => program.methods
      .lowerOutflowCap({ baseAmount: baseAmount === null ? null : new BN(baseAmount), quoteAmount: null })
      .accounts({ operator: payer.publicKey, market: fixture.market, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID })
      .transaction();
    await connection.sendTransaction(await lower(1), [payer]);
    trackV2Instruction("lowerOutflowCap", this.test?.title);
    const cut = (await room()).base;
    expect(cut < uncut, `cut ${cut} uncut ${uncut}`).to.equal(true);
    svm.expireBlockhash();
    expect(await failureOf(async () => connection.sendTransaction(await lower(2), [payer]))).to.include("InvalidParameterUpdate");
    // A guardian may not clear the operator cap; only the futarchy authority.
    svm.expireBlockhash();
    expect(await failureOf(async () => sendTransactionWithUncheckedSigners(await guard(SECOND_GUARDIAN, true, true), [payer], [SECOND_GUARDIAN])))
      .to.include("InvalidGuardian");
    expect((await room()).base).to.equal(cut);
    expect((await room()).paused).to.equal(false);
    await connection.sendTransaction(await guard(payer.publicKey, false, true), [payer]);
    expect((await room()).base).to.equal(uncut);
    await resetFutarchyDefaults();
  });

  it("settles protocol swap and interest revenue from source-specific custody", async function () {
    const config = marketConfig();
    const fixture = await addBalancedLiquidity(53, config);
    const treasury = Keypair.generate().publicKey;
    const stakingVault = Keypair.generate().publicKey;
    const treasuryAccounts = await createRecipientAssetAccounts(fixture, treasury);
    const stakingAccounts = await createRecipientAssetAccounts(fixture, stakingVault);

    const updateAuctionConfigTx = await program.methods
      .updateProtocolAuctionConfig({
        lane: { fee: {} },
        acceptedMint: fixture.quoteMint,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateAuctionConfigTx, [payer]);
    trackV2Instruction("updateProtocolAuctionConfig", this.test?.title);

    const auctionArgs = {
      lane: { fee: {} }, source: { swap: {} }, soldMint: fixture.baseMint,
      acceptedMint: null,
      params: {
        virtualSoldReserve: new BN(1_000_000),
        virtualPaymentReserve: new BN(2_000_000),
        soldRatePerDay: new BN(1_000_000),
      },
    };
    const auctionAccounts = {
      authoritySigner: payer.publicKey, futarchyAuthority, market: fixture.market,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    };
    const outsider = Keypair.generate();
    svm.airdrop(outsider.publicKey, BigInt(LAMPORTS_PER_SOL));
    const unauthorized = await program.methods.configureProtocolAuction(auctionArgs)
      .accounts({ ...auctionAccounts, authoritySigner: outsider.publicKey }).transaction();
    const unconfiguredMarket = Buffer.from(svm.getAccount(fixture.market)!.data);
    let authorityError: unknown;
    try { await connection.sendTransaction(unauthorized, [payer, outsider]); } catch (error) { authorityError = error; }
    expect(String(authorityError)).to.include("InvalidFutarchyAuthority");
    expect(Buffer.from(svm.getAccount(fixture.market)!.data)).to.deep.equal(unconfiguredMarket);
    const configureAuctionTx = await program.methods.configureProtocolAuction(auctionArgs)
      .accounts(auctionAccounts).transaction();
    await connection.sendTransaction(configureAuctionTx, [payer]);
    trackV2Instruction("configureProtocolAuction", this.test?.title);
    const readMarket = () => accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    const configured = readMarket().base_side.fees.fee_swap_auction;
    expect(configured.last_update_slot.toString()).to.equal(svm.getClock().slot.toString());
    expect(readMarket().base_side.fees.swap_protocol_fee_liability.toNumber()).to.equal(0);

    const updateAuctionRecipientsTx = await program.methods
      .updateProtocolAuctionRecipients({
        lane: { fee: {} },
        treasury,
        stakingVault,
        treasuryBps: 10_000,
        stakingVaultBps: 0,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateAuctionRecipientsTx, [payer]);
    trackV2Instruction("updateProtocolAuctionRecipients", this.test?.title);

    const updateRevenueTx = await program.methods
      .updateProtocolRevenue({
        swapBps: 4_999,
        interestBps: 0,
        maxReferralInterestShareBps: null,
        protocolAuctionSplit: null,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateRevenueTx, [payer]);
    trackV2Instruction("updateProtocolRevenue", this.test?.title);

    const auctionClock = svm.getClock();
    auctionClock.slot += BigInt(86_400_000 / Number(idl.constants.find(({ name }: { name: string }) => name === "TARGET_MS_PER_SLOT")!.value));
    auctionClock.unixTimestamp += 86_400n;
    svm.setClock(auctionClock);
    svm.expireBlockhash();
    // At the protocol's 49.99% share, a 2,400 sale's 7-8 atom base fee
    // leaves exactly the 3 atoms of protocol revenue the auction sells.
    await swapBaseForQuote(fixture, [], 2_400, 1);
    expect(readMarket().base_side.fees.swap_protocol_fee_liability.toNumber()).to.equal(3);
    expect(readMarket().base_side.fees.fee_swap_auction).to.deep.equal(configured);
    const sdkQuote = quoteProtocolAuction({
      auction: {
        virtualSoldReserve: configured.virtual_sold_reserve,
        virtualPaymentReserve: configured.virtual_payment_reserve,
        soldRatePerDay: configured.sold_rate_per_day,
        lastUpdateSlot: configured.last_update_slot,
        streamRemainder: configured.stream_remainder,
        stakingRemainderBps: configured.staking_remainder_bps,
      },
      soldNetAmount: 3n, currentSlot: svm.getClock().slot,
    });

    const settleTx = await program.methods
      .settleProtocolAuction({
        lane: { fee: {} },
        source: { swap: {} },
        soldAmount: new BN(3),
        maxPaymentAmount: new BN(1_000),
      })
      .accounts({
        bidder: payer.publicKey,
        market: fixture.market,
        futarchyAuthority,
        soldMint: fixture.baseMint,
        acceptedMint: fixture.quoteMint,
        soldVault: fixture.baseReserveVault,
        bidderPaymentAccount: fixture.ownerQuoteAccount,
        bidderReceiveAccount: fixture.ownerBaseAccount,
        treasuryPaymentAccount: treasuryAccounts.quoteAccount,
        // The staking vault is unpaid here, so any account of the accepted
        // mint takes its zero share.
        stakingVaultPaymentAccount: treasuryAccounts.quoteAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    // Rejected price limits must leave custody and the persisted clock intact.
    const failureSnapshot = Buffer.from(svm.getAccount(fixture.market)!.data);
    const rejected = await program.methods.settleProtocolAuction({
      lane: { fee: {} }, source: { swap: {} },
      soldAmount: new BN(3), maxPaymentAmount: new BN(1),
    }).accounts({
      bidder: payer.publicKey, market: fixture.market, futarchyAuthority,
      soldMint: fixture.baseMint, acceptedMint: fixture.quoteMint,
      soldVault: fixture.baseReserveVault, bidderPaymentAccount: fixture.ownerQuoteAccount,
      bidderReceiveAccount: fixture.ownerBaseAccount,
      treasuryPaymentAccount: treasuryAccounts.quoteAccount,
      stakingVaultPaymentAccount: stakingAccounts.quoteAccount,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    let rejectedError: unknown;
    try { await connection.sendTransaction(rejected, [payer]); } catch (error) { rejectedError = error; }
    expect(String(rejectedError)).to.include("InsufficientAuctionPayment");
    expect(Buffer.from(svm.getAccount(fixture.market)!.data)).to.deep.equal(failureSnapshot);
    expect((await getAccount(connection as any, treasuryAccounts.quoteAccount)).amount).to.equal(0n);
    // A paid recipient cannot bid, even with one account in both roles, where
    // the transfer would move nothing.
    const setFeeTreasury = (owner: PublicKey) => program.methods.updateProtocolAuctionRecipients({
      lane: { fee: {} }, treasury: owner, stakingVault: null, treasuryBps: null, stakingVaultBps: null,
    }).accounts({
      authoritySigner: payer.publicKey, futarchyAuthority, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    await connection.sendTransaction(await setFeeTreasury(payer.publicKey), [payer]);
    const selfPaid = await program.methods.settleProtocolAuction({
      lane: { fee: {} }, source: { swap: {} },
      soldAmount: new BN(3), maxPaymentAmount: new BN(1_000),
    }).accounts({
      bidder: payer.publicKey, market: fixture.market, futarchyAuthority,
      soldMint: fixture.baseMint, acceptedMint: fixture.quoteMint,
      soldVault: fixture.baseReserveVault, bidderPaymentAccount: fixture.ownerQuoteAccount,
      bidderReceiveAccount: fixture.ownerBaseAccount,
      treasuryPaymentAccount: fixture.ownerQuoteAccount,
      stakingVaultPaymentAccount: stakingAccounts.quoteAccount,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    let selfPaidError: unknown;
    try { await connection.sendTransaction(selfPaid, [payer]); } catch (error) { selfPaidError = error; }
    expect(String(selfPaidError)).to.include("InvalidRecipient");
    expect(Buffer.from(svm.getAccount(fixture.market)!.data)).to.deep.equal(failureSnapshot);
    // The futarchy treasury is the fee lane's treasury, so setting
    // it through the revenue-recipient path reroutes settlement too.
    const restoreTreasury = await program.methods.updateRevenueRecipients({
      futarchyTreasury: treasury, buybacksVault: null, teamTreasury: null,
    }).accounts({
      authoritySigner: payer.publicKey, futarchyAuthority, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    await connection.sendTransaction(restoreTreasury, [payer]);
    const rerouted = accountCoder.decode("FutarchyAuthority", Buffer.from(svm.getAccount(futarchyAuthority)!.data)) as any;
    expect(rerouted.fee_auction.recipients.treasury.toString()).to.equal(treasury.toString());
    await connection.sendTransaction(settleTx, [payer]);
    trackV2Instruction("settleProtocolAuction", this.test?.title);

    const treasuryQuoteBalance = await getAccount(connection as any, treasuryAccounts.quoteAccount);
    expect(treasuryQuoteBalance.amount).to.equal(sdkQuote.paymentAmount);
    expect(treasuryQuoteBalance.amount).to.equal(2n); // Continuous curve aged before its first fill.
    const settledCurve = readMarket().base_side.fees.fee_swap_auction;
    expect(settledCurve.last_update_slot.toString()).to.equal(svm.getClock().slot.toString());
    expect(settledCurve.virtual_sold_reserve.toString()).to.equal(sdkQuote.nextState.virtualSoldReserve.toString());
    expect(settledCurve.virtual_payment_reserve.toString()).to.equal(sdkQuote.nextState.virtualPaymentReserve.toString());
    const marketAccount = svm.getAccount(fixture.market);
    expect(marketAccount).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(marketAccount!.data)) as any;
    expect(decoded.base_side.fees.swap_protocol_fee_liability.toNumber()).to.equal(0);
    // Below a 50% protocol share the LPs keep part of every base fee. Selling
    // the protocol's 3 atoms leaves custody backing exactly the swap-fee
    // liabilities still owed: the LPs' claimable share.
    const remainingSwapFeeLiability =
      BigInt(decoded.base_side.fees.swap_fee_liability.toString()) +
      BigInt(decoded.base_side.fees.unallocated_swap_fee_liability.toString()) +
      BigInt(decoded.base_side.fees.swap_buyback_fee_liability.toString());
    expect(remainingSwapFeeLiability > 0n).to.equal(true);
    expect(BigInt(decoded.base_side.fees.swap_fee_custody_balance.toString())).to.equal(remainingSwapFeeLiability);
    const baseReserveVault = await getAccount(connection as any, fixture.baseReserveVault);
    expect(baseReserveVault.amount).to.equal(
      BigInt(decoded.base_side.reserves.cash_reserve.toString()) +
        BigInt(decoded.base_side.fees.swap_fee_custody_balance.toString())
    );

    // Fresh fees after an empty auction retain its current curve and clock.
    await swapBaseForQuote(fixture, [], 1_001, 1);
    expect(readMarket().base_side.fees.swap_protocol_fee_liability.toNumber()).to.be.greaterThan(0);
    expect(readMarket().base_side.fees.fee_swap_auction).to.deep.equal(settledCurve);

    const updateInterestAuctionConfigTx = await program.methods
      .updateProtocolAuctionConfig({
        lane: { fee: {} },
        acceptedMint: fixture.baseMint,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateInterestAuctionConfigTx, [payer]);

    const updateInterestRevenueTx = await program.methods
      .updateProtocolRevenue({
        swapBps: 0,
        interestBps: 10_000,
        maxReferralInterestShareBps: null,
        protocolAuctionSplit: null,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateInterestRevenueTx, [payer]);

    const borrowPositionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(
      fixture.market,
      payer.publicKey,
      borrowPositionId
    )[0];
    const depositTx = await program.methods
      .depositCollateral({
        positionId: borrowPositionId,
        depositAmount: new BN(20_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(depositTx, [payer]);

    const borrowTx = await program.methods
      .borrow({
        borrowAmount: new BN(10_000),
        minDebtAmountOut: new BN(10_000),
        minLiquidationCfBps: 8_500,
        referrer: null,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner: null,
        referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(borrowTx, [payer]);

    advanceClockByYear();
    const repayTx = await program.methods
      .repay({ repayAmount: new BN(5_000) })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner: null,
        referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(repayTx, [payer]);

    const beforeInterestSettlementAccount = svm.getAccount(fixture.market);
    expect(beforeInterestSettlementAccount).to.not.equal(null);
    const beforeInterestSettlement = accountCoder.decode(
      "Market",
      Buffer.from(beforeInterestSettlementAccount!.data)
    ) as any;
    const interestLiability = BigInt(
      beforeInterestSettlement.quote_side.fees.interest_protocol_fee_liability.toString()
    );
    expect(interestLiability > 0n).to.equal(true);
    const quoteReserveVaultBefore = await getAccount(
      connection as any,
      fixture.quoteReserveVault
    );
    const quoteSwapCustodyBefore = BigInt(
      beforeInterestSettlement.quote_side.fees.swap_fee_custody_balance.toString()
    );

    const configureInterestTx = await program.methods.configureProtocolAuction({
      lane: { fee: {} }, source: { interest: {} }, soldMint: fixture.quoteMint,
      acceptedMint: fixture.baseMint,
      params: { virtualSoldReserve: new BN(10_000_000), virtualPaymentReserve: new BN(10_000_000), soldRatePerDay: new BN(0) },
    }).accounts({ authoritySigner: payer.publicKey, futarchyAuthority, market: fixture.market,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).transaction();
    await connection.sendTransaction(configureInterestTx, [payer]);
    // A lane default change and the interest curve leave the swap curve untouched.
    expect(readMarket().base_side.fees.fee_swap_auction).to.deep.equal(settledCurve);
    expect(readMarket().base_side.fees.fee_swap_auction.accepted_mint.equals(fixture.quoteMint)).to.equal(true);

    const settleInterestTx = await program.methods
      .settleProtocolAuction({
        lane: { fee: {} },
        source: { interest: {} },
        soldAmount: new BN(interestLiability.toString()),
        maxPaymentAmount: new BN(100_000),
      })
      .accounts({
        bidder: payer.publicKey,
        market: fixture.market,
        futarchyAuthority,
        soldMint: fixture.quoteMint,
        acceptedMint: fixture.baseMint,
        // Booked protocol interest sits in the reserve vault, outside cash.
        soldVault: fixture.quoteReserveVault,
        bidderPaymentAccount: fixture.ownerBaseAccount,
        bidderReceiveAccount: fixture.ownerQuoteAccount,
        treasuryPaymentAccount: treasuryAccounts.baseAccount,
        stakingVaultPaymentAccount: stakingAccounts.baseAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(settleInterestTx, [payer]);

    const afterInterestSettlementAccount = svm.getAccount(fixture.market);
    expect(afterInterestSettlementAccount).to.not.equal(null);
    const afterInterestSettlement = accountCoder.decode(
      "Market",
      Buffer.from(afterInterestSettlementAccount!.data)
    ) as any;
    expect(
      afterInterestSettlement.quote_side.fees.interest_protocol_fee_liability.toNumber()
    ).to.equal(0);
    const quoteReserveVaultAfter = await getAccount(
      connection as any,
      fixture.quoteReserveVault
    );
    expect(quoteReserveVaultBefore.amount - quoteReserveVaultAfter.amount).to.equal(
      interestLiability
    );
    expect(
      BigInt(afterInterestSettlement.quote_side.fees.swap_fee_custody_balance.toString())
    ).to.equal(quoteSwapCustodyBefore);
    // Selling booked protocol interest leaves reserve cash untouched.
    expect(afterInterestSettlement.quote_side.reserves.cash_reserve.toString()).to.equal(
      beforeInterestSettlement.quote_side.reserves.cash_reserve.toString()
    );

    await resetFutarchyDefaults();
  });

  it("checkpoints active hLP vaults during swaps with canonical vault accounts", async function () {
    const fixture = await addBalancedLiquidity(51);
    const hedge = await openBaseHedge(fixture);
    const srlpBefore = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );

    const preview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: new BN(1_000) })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewSwap", this.test?.title);

    const activeHlpMeasurement = await swapBaseForQuote(fixture, hlpSwapAccounts(fixture));
    recordSwapComputeScenario("hlp_active", activeHlpMeasurement);
    await expectSwapMarketState(cpiEvent(activeHlpMeasurement.transaction, "swapExecuted"), fixture.market);
    const rebalance = cpiEvent(activeHlpMeasurement.transaction, "hlpRebalanced");
    expect(rebalance.market.equals(fixture.market)).to.equal(true);
    expect(rebalance.baseHlpSrlpMinted.isZero()).to.equal(true);
    expect(rebalance.baseHlpSrlpBurned.gt(new BN(0))).to.equal(true);
    expect(rebalance.quoteHlpSrlpMinted.isZero()).to.equal(true);
    expect(rebalance.quoteHlpSrlpBurned.isZero()).to.equal(true);
    expect(cpiEvents(activeHlpMeasurement.transaction).filter((event) =>
      event.name === "liquidityAdded" || event.name === "liquidityRemoved"
    )).to.have.length(0);
    trackV2Instruction("swap", this.test?.title);

    const srlpAfter = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(srlpAfter.amount < srlpBefore.amount).to.equal(true);
    expect(BigInt(rebalance.baseHlpSrlpBurned.toString())).to.equal(srlpBefore.amount - srlpAfter.amount);
    expect(BigInt(rebalance.baseHlpSrlpSharesAfter.toString())).to.equal(srlpAfter.amount);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_hlp_vault.hlp_supply.toNumber()).to.equal(10_000);
    expect(decoded.base_hlp_vault.srlp_shares.toNumber()).to.be.lessThan(14_142);
    expect(decoded.base_side.reserves.live_reserve.toString()).to.equal(
      preview.reserveInLiveReserve.toString()
    );
    expect(decoded.quote_side.reserves.live_reserve.toString()).to.equal(
      preview.reserveOutLiveReserve.toString()
    );
  });

  it("executes critical hLP recovery through an ordinary swap", async function () {
    const fixture = await addBalancedLiquidity(124, marketConfig(), {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });
    await openBaseHedge(fixture, 10_000_000);

    const accountBefore = svm.getAccount(fixture.market);
    expect(accountBefore).to.not.equal(null);
    const stressed = accountCoder.decode(
      "Market",
      Buffer.from(accountBefore!.data)
    ) as any;
    // Canonical entry rounds the initial debt down to match its srLP claim.
    // Stress the actual funded claim past 9/8, rather than multiplying a
    // nominal index and accidentally remaining one atom below the boundary.
    const oppositeClaim = BigInt(stressed.quote_side.reserves.live_reserve.toString())
      * BigInt(stressed.base_hlp_vault.srlp_shares.toString())
      / BigInt(stressed.base_side.shares.srlp_supply.toString());
    const debtShares = BigInt(stressed.base_hlp_vault.debt_shares.toString());
    const criticalDebt = (oppositeClaim * 9n + 7n) / 8n;
    const criticalIndex = ((criticalDebt + 1n) * 1_000_000_000n + debtShares - 1n) / debtShares;
    stressed.debt.quote_borrow_index_nad = new BN(criticalIndex.toString());
    const marketLayout = (accountCoder as any).accountLayouts.get("Market");
    const marketBody = Buffer.alloc(accountBefore!.data.length - 8);
    const marketBodyLength = marketLayout.layout.encode(stressed, marketBody);
    const stressedData = Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"),
      marketBody.subarray(0, marketBodyLength),
    ]);
    expect(stressedData.length).to.equal(accountBefore!.data.length);
    svm.setAccount(fixture.market, {
      ...accountBefore!,
      data: new Uint8Array(stressedData),
    });

    const tx = await program.methods
      .swap({
        exactAssetIn: new BN(350_000),
        minAssetOut: new BN(1),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        trader: payer.publicKey,
        assetInMint: fixture.quoteMint,
        assetOutMint: fixture.baseMint,
        reserveInVault: fixture.quoteReserveVault,
        reserveOutVault: fixture.baseReserveVault,
        traderAssetInAccount: fixture.ownerQuoteAccount,
        traderAssetOutAccount: fixture.ownerBaseAccount,
        instructionsSysvar: SYSVAR_INSTRUCTIONS_PUBKEY,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .remainingAccounts(hlpSwapAccounts(fixture))
      .transaction();
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("swap", this.test?.title);
    const recovery = cpiEvent(tx, "swapExecuted");
    expect(recovery.origin).to.deep.equal({ spot: {} });
    expect(recovery.hlpRecoveryCritical).to.equal(true);
    expect(recovery.hlpRecoveryMatchedInput.toNumber()).to.be.greaterThan(0);
    expect(recovery.hlpRecoveryBonusOutput.toNumber()).to.be.greaterThan(0);
  });

  it("settles vault-wide hLP flash recovery atomically with SDK quotes and fee tokens", async function () {
    this.timeout(180_000);
    const raw = (v: any) => BigInt(v.toString());
    for (const fees of [false, true]) for (const amp of [1, 4]) for (const target of ["base", "quote"] as const) for (const mode of ["inventory", "amm", "full"]) {
      const config = marketConfig();
      config.amm.peakAmplificationNad = new BN(amp * 1_000_000_000);
      config.amm.coreHalfWidthBps = amp === 1 ? 0 : 100;
      config.amm.fadeWidthBps = amp === 1 ? 0 : 400;
      const tokenProgram = fees ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
      const f = await addBalancedLiquidity(273, config, {
        baseDeposit: 1_000_000_000_000, quoteDeposit: 1_000_000_000_000, minSrlp: 1,
        baseMint: 3_000_000_000_000, quoteMint: 3_000_000_000_000,
      }, 6, tokenProgram, fees ? {
        base: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
        quote: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
      } : undefined);
      const baseHedge = await openBaseHedge(f, 20_000_000_000);
      await openQuoteHedge(f, 20_000_000_000);
      const account = svm.getAccount(f.market)!;
      const m = accountCoder.decode("Market", Buffer.from(account.data)) as any;
      const borrowed = target === "base" ? "quote" : "base";
      const indexName = `${borrowed}_borrow_index_nad`;
      const earlyRescue = !fees && amp === 1 && target === "base" && mode === "inventory";
      m.debt[indexName] = new BN((raw(m.debt[indexName]) * (earlyRescue ? 101n : mode === "full" ? 300n : 125n) / 100n).toString());
      const layout = (accountCoder as any).accountLayouts.get("Market").layout;
      const body = Buffer.alloc(account.data.length - 8);
      const length = layout.encode(m, body);
      svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length),
      ])) });
      const sdk = new DuskHlpLiquidations(createDuskProgram({ provider: program.provider }) as any, payer.publicKey);
      const paymentRoute = async (c: any) => {
        const mint = await getMint(connection as any, c.debtMint, undefined, tokenProgram);
        const schedule = getTransferFeeConfig(mint);
        const fee = schedule ? calculateEpochFee(schedule, svm.getClock().epoch, c.requiredPaymentCredit) : 0n;
        const gross = fee > 0n ? grossLiquidationPayment(c.requiredPaymentCredit, {
          basisPoints: schedule!.newerTransferFee.transferFeeBasisPoints, maximumFee: schedule!.newerTransferFee.maximumFee,
        }) : c.requiredPaymentCredit;
        const payment = createTransferCheckedInstruction(mode === "amm" ? c.buyerDebtAccount : (target === "base" ? f.ownerQuoteAccount : f.ownerBaseAccount),
          c.debtMint, c.repaymentVault, payer.publicKey, gross, 6, [], tokenProgram);
        if (mode !== "amm") return [payment];
        // The route funds its obligation entirely by selling the flashed tokens
        // through Dusk, with no fallback debit from the keeper's inventory.
        const swap = await program.methods.swap({ exactAssetIn: c.quote.collateralCredit, minAssetOut: new BN(gross.toString()) }).accounts({
          market: f.market, futarchyAuthority, trader: payer.publicKey,
          assetInMint: c.collateralMint, assetOutMint: c.debtMint,
          reserveInVault: target === "base" ? f.baseReserveVault : f.quoteReserveVault,
          reserveOutVault: target === "base" ? f.quoteReserveVault : f.baseReserveVault,
          traderAssetInAccount: c.buyerCollateralAccount, traderAssetOutAccount: c.buyerDebtAccount,
          tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        }).remainingAccounts(hlpSwapAccounts(f)).instruction();
        return [swap, payment];
      };
      // These plans only exercise rejected variants, so the loss cap stays open.
      const built = await sdk.buildFlash({ market: f.market, targetAsset: target, buyer: payer.publicKey, allowFull: mode === "full",
        maxSocializedLoss: (1n << 64n) - 1n, route: paymentRoute });
      const measuredPreview = await simulateReturnData(await program.methods.previewHlpFlash(target === "base" ? 0 : 1).accounts({
        market: f.market, futarchyAuthority,
        targetHlpMint: target === "base" ? f.baseHlpMint : f.quoteHlpMint,
        targetMint: target === "base" ? f.baseMint : f.quoteMint,
        borrowedMint: target === "base" ? f.quoteMint : f.baseMint,
      }).transaction());
      const decodedPreview = sdk.program.coder.types.decode("hlpFlashQuote", measuredPreview) as any;
      expect(decodedPreview.payment.toString()).to.equal(built.quote.payment.toString());
      expect(built.quote.full).to.equal(mode === "full");
      if (earlyRescue) expect(raw(built.quote.payment) > 0n).to.equal(true);
      if (mode === "full") {
        let rejected: unknown;
        try { await sdk.buildFlash({ market: f.market, targetAsset: target, buyer: payer.publicKey, maxSocializedLoss: 0n, route: paymentRoute }); }
        catch (e) { rejected = e; }
        expect(String(rejected)).to.include("set allowFull explicitly");
      }
      const tableStub = new TransactionInstruction({ programId: DUSK_PROGRAM_ID, data: Buffer.alloc(0),
        keys: built.instructions.flatMap(ix => [...ix.keys, { pubkey: ix.programId, isWritable: false, isSigner: false }]) });
      const lastHash = svm.getSlotHashes()[0];
      lastHash.slot = svm.getClock().slot; lastHash.hash = (await connection.getLatestBlockhash()).blockhash;
      svm.setSlotHashes([lastHash]);
      const lookupPlan = marketCreationLookupTablePlan({ payer: payer.publicKey, recentSlot: Number(lastHash.slot), initializeMarketInstruction: tableStub });
      await connection.sendTransaction(new Transaction().add(lookupPlan.createInstruction), [payer]);
      for (const ix of lookupPlan.extendInstructions) await connection.sendTransaction(new Transaction().add(ix), [payer]);
      svm.warpToSlot(svm.getClock().slot + 1n); svm.expireBlockhash();
      const lookup = new AddressLookupTableAccount({ key: lookupPlan.address,
        state: AddressLookupTableAccount.deserialize(svm.getAccount(lookupPlan.address)!.data) });
      const versioned = async (instructions: readonly TransactionInstruction[]) => {
        const tx = new VersionedTransaction(new TransactionMessage({ payerKey: payer.publicKey,
          recentBlockhash: (await connection.getLatestBlockhash()).blockhash, instructions: [...instructions],
        }).compileToV0Message([lookup]));
        tx.sign([payer]); expect(tx.serialize().length).to.be.at.most(1232); return tx;
      };
      // A missing settlement and an underpayment must revert the entire begin,
      // including market state, collateral transfer, and new session creation.
      for (const bad of [built.instructions.slice(0, -1), built.instructions.map((ix, i) => {
        if (i !== built.settleIndex - 1) return ix;
        const data = Buffer.from(ix.data); data.writeBigUInt64LE(1n, 1);
        return new TransactionInstruction({ programId: ix.programId, keys: ix.keys, data });
      })]) {
        const before = Buffer.from(svm.getAccount(f.market)!.data);
        const reserve = (await getAccount(connection as any, target === "base" ? f.baseReserveVault : f.quoteReserveVault, undefined, tokenProgram)).amount;
        let rejected: unknown;
        try { await connection.sendTransaction(await versioned(bad)); } catch (e) { rejected = e; }
        expect(rejected, `amp=${amp} target=${target} fees=${fees}`).to.not.equal(undefined);
        expect(Buffer.from(svm.getAccount(f.market)!.data).equals(before)).to.equal(true);
        expect((await getAccount(connection as any, target === "base" ? f.baseReserveVault : f.quoteReserveVault, undefined, tokenProgram)).amount).to.equal(reserve);
        expect(svm.getAccount(built.session)).to.equal(null);
      }
      // The reviewed quote caps a full close's principal write-off at its own.
      const reviewed = await sdk.preview({ market: f.market, targetAsset: target });
      const good = await sdk.buildFlash({ market: f.market, targetAsset: target, buyer: payer.publicKey, allowFull: mode === "full",
        quote: reviewed, route: paymentRoute });
      let simulation: any;
      try {
        simulation = await sdk.get.simulateWithContext(good.instructions, {
          lookupTables: [lookup], requireReturnData: false,
        });
      } catch (e: any) {
        // A direct Dusk route is optional: native recovery is the ordinary
        // swap path, while flash primarily permits inventory and external
        // execution. With both hLPs active, the concentrated amp=4 swap plus
        // begin/settle exceeds the transaction CU ceiling. Preserve this case
        // as an explicit feasibility check instead of silently promising it.
        if (mode === "amm" && amp === 4) {
          const failure = JSON.stringify(e.simulation?.value?.err ?? null);
          const logs = e.simulation?.value?.logs?.join("\n") ?? "";
          expect(e?.name).to.equal("DuskSimulationError");
          expect(
            logs.includes("exceeded CUs meter") ||
              failure.includes("ComputationalBudgetExceeded") ||
              failure.includes("ProgramFailedToComplete"),
            `unexpected amp=4 direct-route failure: ${failure}\n${logs}`
          ).to.equal(true);
          continue;
        }
        throw new Error(`amp=${amp} target=${target} fees=${fees} mode=${mode}: ${e}\n${e.simulation?.value?.logs?.join("\n")}`);
      }
      expect(simulation.value.err).to.equal(null);
      const tx = await versioned(good.instructions);
      const beforeTarget = await getAccount(connection as any, good.buyerCollateralAccount, undefined, tokenProgram).catch(() => ({ amount: 0n }));
      await connection.sendTransaction(tx);
      const e = cpiEvent(tx as any, "hlpFlashSettled");
      expect(e.quote.payment.toString()).to.equal(good.quote.payment.toString());
      expect(e.quote.collateralDebit.toString()).to.equal(good.quote.collateralDebit.toString());
      expect((await getAccount(connection as any, good.buyerCollateralAccount, undefined, tokenProgram)).amount - beforeTarget.amount)
        .to.equal(mode === "amm" ? 0n : raw(good.quote.collateralCredit));
      expect(svm.getAccount(good.session)).to.equal(null);
      if (fees) await expectWithheldFeeVault(good.repaymentVault);
      else expectRepaymentVaultClosed(good.repaymentVault, tx, tokenProgram, lookup);
      const after = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
      for (const side of ["base", "quote"]) {
        const v = after[`${side}_hlp_vault`], other = side === "base" ? "quote" : "base";
        const supply = raw(after.base_side.shares.srlp_supply);
        // The vault's srLP claim is on the pricing reserve: live reserve less
        // credited interest and the protocol's unpaid share. Funding interest
        // is settled without a token transfer, so no transfer fee applies.
        const otherLedger = after[`${other}_side`].fees.ledger;
        const curveReserve = raw(after[`${other}_side`].reserves.live_reserve) + raw(otherLedger.funding_recognized)
          + raw(otherLedger.deficit) - raw(otherLedger.credited) - raw(otherLedger.protocol_unpaid);
        const claim = curveReserve * raw(v.srlp_shares) / supply;
        const debt = (raw(v.debt_shares) * raw(after.debt[`${other}_borrow_index_nad`]) + 999_999_999n) / 1_000_000_000n;
        if (mode !== "full") expect((debt > claim ? debt - claim : claim - debt) <= 2n,
          `fees=${fees} amp=${amp} target=${target} mode=${mode} side=${side} debt=${debt} claim=${claim}`).to.equal(true);
        if (mode === "full" && side === target) {
          expect(raw(e[`${side}HlpSrlpBurned`]) > 0n).to.equal(true);
          expect(raw(v.srlp_shares)).to.equal(0n); expect(raw(v.debt_shares)).to.equal(0n);
          expect(raw(v.hlp_supply)).to.equal(raw(m[`${side}_hlp_vault`].hlp_supply));
          expect(raw(e.loss.interestCanceled) > 0n).to.equal(true);
        }
        expect(raw(after[`${side}_side`].reserves.flash_receivable)).to.equal(0n);
        expect(raw(v.flash_collateral_debit)).to.equal(0n);
        const custody = await getAccount(connection as any, side === "base" ? f.baseReserveVault : f.quoteReserveVault, undefined, tokenProgram);
        const ledger = after[`${side}_side`];
        expect(custody.amount).to.equal(reserveCustody(ledger));
      }
      if (earlyRescue) {
        // Begin recreates the closed vault. An unpaid session must roll back that creation.
        const account = svm.getAccount(f.market)!;
        const accrued = accountCoder.decode("Market", Buffer.from(account.data)) as any;
        accrued.debt.quote_borrow_index_nad = new BN((raw(accrued.debt.quote_borrow_index_nad) * 5n / 4n).toString());
        const data = Buffer.alloc(account.data.length - 8), length = layout.encode(accrued, data);
        svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
          (accountCoder as any).accountDiscriminator("Market"), data.subarray(0, length),
        ])) });
        const unpaid = await sdk.buildFlash({ market: f.market, targetAsset: target, buyer: payer.publicKey,
          maxSocializedLoss: 0n, route: () => [],
        });
        const before = Buffer.from(svm.getAccount(f.market)!.data);
        let rejected: unknown;
        try { await connection.sendTransaction(await versioned(unpaid.instructions)); } catch (e) { rejected = e; }
        expect(String(rejected)).to.include("InsufficientAmount");
        expect(Buffer.from(svm.getAccount(f.market)!.data).equals(before)).to.equal(true);
        expectRepaymentVaultClosed(good.repaymentVault);
        const supply = (await getMint(connection as any, f.baseHlpMint, undefined, TOKEN_2022_PROGRAM_ID)).supply;
        await burnHlpDirectly(f.baseHlpMint, baseHedge.ownerBaseHlpAccount, supply);
        svm.expireBlockhash();
        let previewError: any;
        try { await sdk.preview({ market: f.market, targetAsset: "base" }); }
        catch (error) { previewError = error; }
        expect(previewError?.simulation?.value?.logs?.join("\n")).to.include("InsufficientLiquidity");
        let beginError: unknown;
        try { await connection.sendTransaction(await versioned(unpaid.instructions)); }
        catch (error) { beginError = error; }
        expect(String(beginError)).to.include("InsufficientLiquidity");
        expect(Buffer.from(svm.getAccount(f.market)!.data).equals(before)).to.equal(true);
        expect(svm.getAccount(good.session)).to.equal(null);
      }
      for (const name of ["previewHlpFlash", "beginHlpFlash", "settleHlpFlash"]) trackV2Instruction(name, this.test?.title);
    }
  });

  it("closes terminal hLP with a caller bounty and permits receipt cleanup despite another distressed vault", async function () {
    const fixture = await addBalancedLiquidity(125, marketConfig(), {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });
    const hedge = await openBaseHedge(fixture, 10_000_000);
    await openQuoteHedge(fixture, 10_000_000);

    // Exercise the SDK's actual simulation envelope, including its inserted
    // compute budgets, against the SVM rather than a mocked RPC response.
    const sdkPreview = await new DuskGet(program as any, payer.publicKey).simulateReturnData(
      await program.methods.previewMarket().accounts({ market: fixture.market }).instruction()
    );
    expect(decodePreviewMarketReturnData(sdkPreview)).to.not.equal(null);

    const marketPreview = decodePreviewMarketReturnData(
      await simulateReturnData(
        await program.methods
          .previewMarket()
          .accounts({
            market: fixture.market,
          })
          .transaction()
      )
    ) as any;
    const accountBefore = svm.getAccount(fixture.market);
    expect(accountBefore).to.not.equal(null);
    const terminal = accountCoder.decode(
      "Market",
      Buffer.from(accountBefore!.data)
    ) as any;
    const srlpSupply = BigInt(terminal.base_side.shares.srlp_supply.toString());
    const vaultShares = BigInt(terminal.base_hlp_vault.srlp_shares.toString());
    const targetClaim =
      (BigInt(terminal.base_side.reserves.live_reserve.toString()) * vaultShares) /
      srlpSupply;
    const borrowedClaim =
      (BigInt(terminal.quote_side.reserves.live_reserve.toString()) * vaultShares) /
      srlpSupply;
    const targetCurve = BigInt(marketPreview.amm.executableBaseReserve.toString());
    const borrowedCurve = BigInt(marketPreview.amm.executableQuoteReserve.toString());
    const targetValue = (targetClaim * borrowedCurve) / targetCurve;
    const collateralValue = borrowedClaim + targetValue;
    const principal = BigInt(terminal.base_hlp_vault.debt_principal.toString());
    expect(collateralValue > principal).to.equal(true);
    const debtShares = BigInt(terminal.base_hlp_vault.debt_shares.toString());
    const desiredDebt = collateralValue + 1_000n;
    const borrowIndex =
      (desiredDebt * 1_000_000_000n + debtShares - 1n) / debtShares;
    terminal.debt.quote_borrow_index_nad = new BN(borrowIndex.toString());

    const marketLayout = (accountCoder as any).accountLayouts.get("Market");
    const marketBody = Buffer.alloc(accountBefore!.data.length - 8);
    const marketBodyLength = marketLayout.layout.encode(terminal, marketBody);
    const terminalData = Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"),
      marketBody.subarray(0, marketBodyLength),
    ]);
    expect(terminalData.length).to.equal(accountBefore!.data.length);
    svm.setAccount(fixture.market, {
      ...accountBefore!,
      data: new Uint8Array(terminalData),
    });

    const callerBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);
    const close = () => program.methods
      .closeInsolventHlp({
        targetAsset: 0,

        maxSocializedLoss: new BN("18446744073709551615"),
        minCallerBountyOut: new BN(1),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        caller: payer.publicKey,
        borrowedMint: fixture.quoteMint,
        borrowedReserveVault: fixture.quoteReserveVault,

        callerBountyAccount: fixture.ownerQuoteAccount,
        srlpMint: fixture.srlpMint,
        targetHlpSrlpVault: fixture.baseHlpSrlpVault,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      });
    // The close rebuilds the surviving quote vault at the mark, as the next
    // swap would; its srLP mints and burns need the vaults' srLP accounts.
    let bare = "";
    try { await connection.sendTransaction(await close().transaction(), [payer]); } catch (error) { svm.expireBlockhash(); bare = String(error); }
    expect(bare).to.contain("HlpRebuildAccountsRequired");
    const tx = await close().remainingAccounts(hlpSwapAccounts(fixture)).transaction();
    const closeTx = await connection.sendTransactionMeasured(tx, [payer]);
    trackV2Instruction("closeInsolventHlp", this.test?.title);
    expect(cpiEvents(closeTx.transaction).map((event) => event.name)).to.include("hlpRebalanced");
    console.log(`    Terminal close with the survivor rebuilt: ${closeTx.computeUnits.toLocaleString()} CU`);

    const callerAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(callerAfter.amount > callerBefore.amount).to.equal(true);

    // The retired Base hLP has no reserve or debt claim. A later funding
    // shock to the independent Quote hLP must not prevent burning its tokens.
    const closedAccount = svm.getAccount(fixture.market)!;
    const closed = accountCoder.decode("Market", Buffer.from(closedAccount.data)) as any;
    expect(closed.base_hlp_vault.srlp_shares.isZero()).to.equal(true);
    expect(closed.base_hlp_vault.debt_shares.isZero()).to.equal(true);
    closed.debt.base_borrow_index_nad = new BN("100000000000");
    const shockedBody = Buffer.alloc(closedAccount.data.length - 8);
    const shockedLength = marketLayout.layout.encode(closed, shockedBody);
    svm.setAccount(fixture.market, {
      ...closedAccount,
      data: new Uint8Array(Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"),
        shockedBody.subarray(0, shockedLength),
      ])),
    });
    const baseCashBefore = await getAccount(connection as any, fixture.baseReserveVault);
    const quoteCashBefore = await getAccount(connection as any, fixture.quoteReserveVault);
    const ownerBefore = await getAccount(connection as any, fixture.ownerBaseAccount);
    const cleanup = await program.methods
      .withdrawSingleSided({ hlpAmount: new BN(10_000_000), minTargetAmountOut: new BN(0) })
      .accounts({
        market: fixture.market, futarchyAuthority, owner: payer.publicKey,
        baseMint: fixture.baseMint, quoteMint: fixture.quoteMint,
        srlpMint: fixture.srlpMint, targetHlpMint: fixture.baseHlpMint,
        baseReserveVault: fixture.baseReserveVault, quoteReserveVault: fixture.quoteReserveVault,
        ownerTargetAccount: fixture.ownerBaseAccount, ownerHlpAccount: hedge.ownerBaseHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount, baseYieldAccount: hedge.baseYieldAccount,
        quoteYieldAccount: hedge.quoteYieldAccount, tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(cleanup, [payer]);
    const afterCleanup = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    expect(afterCleanup.base_hlp_vault.hlp_supply.isZero()).to.equal(true);
    expect(afterCleanup.quote_hlp_vault).to.deep.equal(closed.quote_hlp_vault);
    for (const name of Object.keys(closed.debt)) {
      expect(afterCleanup.debt[name].toString(), name).to.equal(closed.debt[name].toString());
    }
    expect((await getAccount(connection as any, fixture.baseReserveVault)).amount).to.equal(baseCashBefore.amount);
    expect((await getAccount(connection as any, fixture.quoteReserveVault)).amount).to.equal(quoteCashBefore.amount);
    expect((await getAccount(connection as any, fixture.ownerBaseAccount)).amount).to.equal(ownerBefore.amount);
    expect((await getAccount(connection as any, hedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
    trackV2Instruction("withdrawSingleSided", this.test?.title);
  });

  it("restarts a terminal hLP vault with a new receipt cohort without assigning old receipts new backing", async function () {
    const fixture = await addBalancedLiquidity(126, marketConfig(), {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });
    const oldHedge = await openBaseHedge(fixture, 10_000_000);
    await initializeLpTransferHook(fixture, fixture.baseHlpMint);
    svm.warpToSlot(svm.getClock().slot + 1n); // hLP minted in a slot earns swap fees from the next slot.
    await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 1_000_000, 1);
    svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.

    const originalAccount = svm.getAccount(fixture.market)!;
    const terminal = accountCoder.decode("Market", Buffer.from(originalAccount.data)) as any;
    const srlpSupply = BigInt(terminal.base_side.shares.srlp_supply.toString());
    const vaultShares = BigInt(terminal.base_hlp_vault.srlp_shares.toString());
    const targetClaim = BigInt(terminal.base_side.reserves.live_reserve.toString()) * vaultShares / srlpSupply;
    const borrowedClaim = BigInt(terminal.quote_side.reserves.live_reserve.toString()) * vaultShares / srlpSupply;
    const preview = decodePreviewMarketReturnData(await simulateReturnData(
      await program.methods.previewMarket().accounts({ market: fixture.market }).transaction()
    )) as any;
    const targetValue = targetClaim * BigInt(preview.amm.executableQuoteReserve.toString()) /
      BigInt(preview.amm.executableBaseReserve.toString());
    const grossClaim = borrowedClaim + targetValue;
    const desiredDebt = grossClaim + grossClaim / 10n;
    const debtShares = BigInt(terminal.base_hlp_vault.debt_shares.toString());
    terminal.debt.quote_borrow_index_nad = new BN(
      ((desiredDebt * 1_000_000_000n + debtShares - 1n) / debtShares).toString()
    );
    const layout = (accountCoder as any).accountLayouts.get("Market");
    const body = Buffer.alloc(originalAccount.data.length - 8);
    const encoded = layout.layout.encode(terminal, body);
    svm.setAccount(fixture.market, {
      ...originalAccount,
      data: new Uint8Array(Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, encoded),
      ])),
    });

    await connection.sendTransaction(await program.methods.closeInsolventHlp({
      targetAsset: 0,

      maxSocializedLoss: new BN("18446744073709551615"),
      minCallerBountyOut: new BN(1),
    }).accounts({
      market: fixture.market, futarchyAuthority, caller: payer.publicKey,
      borrowedMint: fixture.quoteMint, borrowedReserveVault: fixture.quoteReserveVault,
      callerBountyAccount: fixture.ownerQuoteAccount, srlpMint: fixture.srlpMint,
      targetHlpSrlpVault: fixture.baseHlpSrlpVault, tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);

    const freshMint = await createHookedLpMint(fixture.market);
    const oldCohort = deriveHlpCohortAddress(fixture.market, fixture.baseHlpMint)[0];
    await connection.sendTransaction(await program.methods.rotateHlpCohort({
      targetAsset: 0,
    }).accounts({
      payer: payer.publicKey, market: fixture.market, oldHlpMint: fixture.baseHlpMint,
      oldTokenMetadata: deriveTokenMetadataAddress(fixture.baseHlpMint)[0],
      newHlpMint: freshMint, oldCohort, newCohort: deriveHlpCohortAddress(fixture.market, freshMint)[0],
      newTokenMetadata: deriveTokenMetadataAddress(freshMint)[0],
      sysvarInstructions: SYSVAR_INSTRUCTIONS_PUBKEY, token2022Program: TOKEN_2022_PROGRAM_ID,
      tokenMetadataProgram: TOKEN_METADATA_PROGRAM_ID, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    trackV2Instruction("rotateHlpCohort", this.test?.title);

    const oldFrozen = accountCoder.decode("HlpCohort", Buffer.from(svm.getAccount(oldCohort)!.data)) as any;
    expect(oldFrozen.retired).to.equal(true);
    expect(oldFrozen.final_vault.hlp_supply.toString()).to.equal("10000000");
    const rotated = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    expect(rotated.base_side.hlp_mint.equals(freshMint)).to.equal(true);
    expect(rotated.base_hlp_vault.hlp_supply.isZero()).to.equal(true);

    const retiredRecipient = Keypair.generate();
    await connection.requestAirdrop(retiredRecipient.publicKey, LAMPORTS_PER_SOL);
    const retiredRecipientAccount = await createToken2022Ata(fixture.baseHlpMint, retiredRecipient.publicKey);
    await initializeYieldAccounts(
      fixture, retiredRecipient.publicKey, fixture.baseHlpMint, "hlp", false, oldCohort
    );
    await connection.sendTransaction(new Transaction().add(
      await createTransferCheckedWithTransferHookInstruction(
        connection as any, oldHedge.ownerBaseHlpAccount, fixture.baseHlpMint,
        retiredRecipientAccount, payer.publicKey, 1_000_000n, 6, [], undefined, TOKEN_2022_PROGRAM_ID
      )
    ), [payer]);
    expect((await getAccount(connection as any, retiredRecipientAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount)
      .to.equal(1_000_000n);

    await initializeLpTransferHook(fixture, freshMint);
    const freshOwnerAccount = await createToken2022Ata(freshMint, payer.publicKey);
    const freshBaseYieldAccount = deriveYieldAccountAddress(fixture.market, payer.publicKey, freshMint, fixture.baseMint, "hlp")[0];
    const freshQuoteYieldAccount = deriveYieldAccountAddress(fixture.market, payer.publicKey, freshMint, fixture.quoteMint, "hlp")[0];
    await initializeYieldAccounts(fixture, payer.publicKey, freshMint, "hlp");
    await connection.sendTransaction(await program.methods.depositSingleSided({
      depositAmount: new BN(1_000_000), minHlpAmount: new BN(1),
    }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      baseMint: fixture.baseMint, quoteMint: fixture.quoteMint, srlpMint: fixture.srlpMint,
      targetHlpMint: freshMint, baseReserveVault: fixture.baseReserveVault,
      oppositeHlpMint: fixture.quoteHlpMint,
      quoteReserveVault: fixture.quoteReserveVault, ownerTargetAccount: fixture.ownerBaseAccount,
      ownerHlpAccount: freshOwnerAccount,
      hlpSrlpAccount: deriveHlpSrlpVaultAddress(fixture.market, freshMint, fixture.srlpMint)[0],
      baseYieldAccount: freshBaseYieldAccount, quoteYieldAccount: freshQuoteYieldAccount,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).remainingAccounts(hlpSwapAccounts({...fixture, baseHlpSrlpVault: deriveHlpSrlpVaultAddress(fixture.market, freshMint, fixture.srlpMint)[0]})).transaction(), [payer]);
    expect((await getAccount(connection as any, freshOwnerAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount > 0n).to.equal(true);
    expect((await getAccount(connection as any, oldHedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount)
      .to.equal(9_000_000n);

    await connection.sendTransaction(await program.methods.burnRetiredHlpReceipt({
      amount: new BN(9_000_000),
    }).accounts({
      market: fixture.market, owner: payer.publicKey, retiredMint: fixture.baseHlpMint,
      cohort: oldCohort, ownerHlpAccount: oldHedge.ownerBaseHlpAccount,
      baseYieldAccount: oldHedge.baseYieldAccount, quoteYieldAccount: oldHedge.quoteYieldAccount,
      token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    trackV2Instruction("burnRetiredHlpReceipt", this.test?.title);
    const recipientBurn = await program.methods.burnRetiredHlpReceipt({
      amount: new BN(1_000_000),
    }).accounts({
      market: fixture.market, owner: retiredRecipient.publicKey, retiredMint: fixture.baseHlpMint,
      cohort: oldCohort, ownerHlpAccount: retiredRecipientAccount,
      baseYieldAccount: deriveYieldAccountAddress(fixture.market, retiredRecipient.publicKey, fixture.baseHlpMint, fixture.baseMint, "hlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(fixture.market, retiredRecipient.publicKey, fixture.baseHlpMint, fixture.quoteMint, "hlp")[0],
      token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    recipientBurn.feePayer = retiredRecipient.publicKey;
    await connection.sendTransaction(recipientBurn, [retiredRecipient]);
    const retired = accountCoder.decode("HlpCohort", Buffer.from(svm.getAccount(oldCohort)!.data)) as any;
    expect(retired.final_vault.hlp_supply.isZero()).to.equal(true);
    expect((await getAccount(connection as any, oldHedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount)
      .to.equal(0n);
    const active = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    expect(active.base_hlp_vault.hlp_supply.isZero()).to.equal(false);
    const oldYield = accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(oldHedge.baseYieldAccount)!.data)) as any;
    const oldYieldClaim = BigInt(oldYield.accrued_swap_fee_amount.toString()) +
      BigInt(oldYield.accrued_interest_amount.toString());
    expect(oldYieldClaim > 0n).to.equal(true);
    const ownerBeforeHarvest = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount;
    await connection.sendTransaction(await program.methods.harvest({ tokenKind: { hlp: {} } }).accounts({
      market: fixture.market, owner: payer.publicKey, caller: payer.publicKey,
      assetMint: fixture.baseMint, lpMint: fixture.baseHlpMint,
      ownerLpAccount: oldHedge.ownerBaseHlpAccount,
      reserveVault: fixture.baseReserveVault, 
      recipientAssetAccount: fixture.ownerBaseAccount, yieldAccount: oldHedge.baseYieldAccount,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).remainingAccounts([{ pubkey: oldCohort, isSigner: false, isWritable: false }]).transaction(), [payer]);
    expect((await getAccount(connection as any, fixture.ownerBaseAccount)).amount > ownerBeforeHarvest).to.equal(true);
  });

  it("keeps an active base hLP vault exactly hedged through large opposite-direction swaps", async function () {
    this.timeout(120_000);

    const fixture = await addBalancedLiquidity(57, marketConfig(), {
      baseDeposit: 100_000_000_000,
      quoteDeposit: 100_000_000_000,
      minSrlp: 1,
      baseMint: 500_000_000_000,
      quoteMint: 500_000_000_000,
    });
    const hedge = await openBaseHedge(fixture, 10_000_000_000);
    const srlpBefore = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );

    await swapBaseForQuote(
      fixture,
      hlpSwapAccounts(fixture),
      80_000_000_000,
      1
    );
    const residualAccount = svm.getAccount(fixture.market);
    expect(residualAccount).to.not.equal(null);
    const residualMarket = accountCoder.decode(
      "Market",
      Buffer.from(residualAccount!.data)
    ) as any;
    expect(residualMarket.base_hlp_vault.residual_exposure.isZero()).to.equal(true);

    await swapBaseForQuote(
      fixture,
      hlpSwapAccounts(fixture),
      5_000_000_000,
      1
    );

    const residualCorrectionMeasurement = await swapQuoteForBase(
      fixture,
      hlpSwapAccounts(fixture),
      5_000_000_000,
      1
    );
    recordSwapComputeScenario("hlp_active", residualCorrectionMeasurement);
    await expectSwapMarketState(cpiEvent(residualCorrectionMeasurement.transaction, "swapExecuted"), fixture.market);
    trackV2Instruction("swap", this.test?.title);

    const srlpAfter = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(srlpAfter.amount).to.not.equal(srlpBefore.amount);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_hlp_vault.hlp_supply.toString()).to.equal("10000000000");
    expect(decoded.base_hlp_vault.residual_exposure.isZero()).to.equal(true);
  });

  it("checkpoints quote hLP vaults during opposite-direction swaps", async function () {
    const fixture = await addBalancedLiquidity(55);
    const hedge = await openQuoteHedge(fixture);
    const srlpBefore = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );

    await swapQuoteForBase(fixture, hlpSwapAccounts(fixture));
    trackV2Instruction("swap", this.test?.title);

    const srlpAfter = await getAccount(
      connection as any,
      hedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(srlpAfter.amount < srlpBefore.amount).to.equal(true);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.quote_hlp_vault.hlp_supply.toNumber()).to.equal(20_000);
    expect(decoded.quote_hlp_vault.srlp_shares.toNumber()).to.be.lessThan(14_142);
  });

  it("pre-solves and finishes both aggregate hLP vaults in one large swap", async function () {
    const fixture = await addBalancedLiquidity(56, marketConfig(), {
      baseDeposit: 100_000_000_000,
      quoteDeposit: 200_000_000_000,
      minSrlp: 1,
      baseMint: 500_000_000_000,
      quoteMint: 500_000_000_000,
    });
    const baseHedge = await openBaseHedge(fixture, 10_000_000_000);
    const quoteHedge = await openQuoteHedge(fixture, 20_000_000_000);
    const baseHlpSrlpBefore = await getAccount(
      connection as any,
      baseHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const quoteHlpSrlpBefore = await getAccount(
      connection as any,
      quoteHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const aggregateBeforeAccount = svm.getAccount(fixture.market);
    expect(aggregateBeforeAccount).to.not.equal(null);
    const aggregateBefore = accountCoder.decode(
      "Market",
      Buffer.from(aggregateBeforeAccount!.data)
    ) as any;
    expect(aggregateBefore.base_hlp_vault.residual_exposure.isZero()).to.equal(true);
    expect(aggregateBefore.quote_hlp_vault.residual_exposure.isZero()).to.equal(true);
    await swapBaseForQuote(
      fixture,
      hlpSwapAccounts(fixture),
      20_000_000_000,
      1
    );
    trackV2Instruction("swap", this.test?.title);

    const baseHlpSrlpAfter = await getAccount(
      connection as any,
      baseHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const quoteHlpSrlpAfter = await getAccount(
      connection as any,
      quoteHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(baseHlpSrlpAfter.amount).to.not.equal(baseHlpSrlpBefore.amount);
    expect(quoteHlpSrlpAfter.amount).to.not.equal(quoteHlpSrlpBefore.amount);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_hlp_vault.hlp_supply.toString()).to.equal("10000000000");
    expect(decoded.quote_hlp_vault.hlp_supply.toString()).to.equal("20000000000");
  });

  it("rejects a market at any other layout in Dusk and the leverage delegate", async function () {
    // Earlier layouts share the account bytes but stored amounts at another
    // scale. Every entry point refuses them instead of reinterpreting them.
    const fixture = await addBalancedLiquidity(260);
    const current = svm.getAccount(fixture.market)!;
    const market = accountCoder.decode("Market", Buffer.from(current.data)) as any;
    expect(market.version).to.equal(MARKET_LAYOUT_VERSION);
    // The account coder's scratch buffer is smaller than a Market, so the
    // layout re-encodes the account over its own bytes.
    const setLayout = async (version: number) => {
      const data = Buffer.from(current.data);
      (accountCoder as any).accountLayouts.get("Market").layout.encode({ ...market, version }, data, 8);
      svm.setAccount(fixture.market, { ...current, data: new Uint8Array(data) });
    };
    const rejects = async (send: () => Promise<unknown>, error: string) => {
      svm.expireBlockhash();
      let failure: unknown;
      try { await send(); } catch (caught) { failure = caught; }
      expect(String(failure)).to.include(error);
    };
    const orderId = new BN(990);
    const order = PublicKey.findProgramAddressSync([Buffer.from("leverage_entry_order"), fixture.market.toBuffer(),
      payer.publicKey.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
    const fundingVault = getAssociatedTokenAddressSync(fixture.quoteMint, order, true, TOKEN_PROGRAM_ID);
    await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(
      payer.publicKey, fundingVault, order, fixture.quoteMint, TOKEN_PROGRAM_ID)), [payer]);
    const createEntryOrder = async () => connection.sendTransaction(await leverageDelegateProgram.methods
      .createLeverageEntryOrder({
        orderId, positionId: Keypair.generate().publicKey, debtAsset: 1,
        depositAmount: new BN(2_000), protocolFeeDepositAmount: new BN(10), minOwnerRefundOut: new BN(0),
        minMarginAmount: new BN(1_000), executorBounty: new BN(50), multiplierBps: new BN(20_000),
        limitPriceE18: new BN((100n * PRICE_SCALE).toString()), minCollateralOut: new BN(1),
        expiryUnixTimestamp: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600), referrer: null,
      }).accounts({ market: fixture.market, debtMint: fixture.quoteMint, collateralMint: fixture.baseMint, order,
        ownerFundingAccount: fixture.ownerQuoteAccount, fundingVault, owner: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      }).transaction(), [payer]);
    const previewMarket = async () => connection.sendTransaction(
      await program.methods.previewMarket().accounts({ market: fixture.market }).transaction(), [payer]);
    for (const version of [0, MARKET_LAYOUT_VERSION - 1, MARKET_LAYOUT_VERSION + 1]) {
      await setLayout(version);
      await rejects(() => swapBaseForQuote(fixture), "InvalidVersion");
      await rejects(previewMarket, "InvalidVersion");
      await rejects(createEntryOrder, "InvalidMarketVersion");
    }
    await setLayout(MARKET_LAYOUT_VERSION);
    svm.expireBlockhash();
    await swapBaseForQuote(fixture);
    svm.expireBlockhash();
    await previewMarket();
    await createEntryOrder();
    expect(svm.getAccount(order)).to.not.equal(null);
  });

  it("rejects a yield account at a size from a retired build instead of growing it", async function () {
    // Accounts are created at their current size and never resized. The
    // retired devnet layout ended after `bump`, before `harvest_authority`.
    const fixture = await addBalancedLiquidity(184);
    const yieldAccount = deriveYieldAccountAddress(
      fixture.market, payer.publicKey, fixture.srlpMint, fixture.baseMint, "srlp"
    )[0];
    const current = svm.getAccount(yieldAccount)!;
    const retiredSize = 234;
    expect(current.data.length).to.be.greaterThan(retiredSize);
    const retired = new Uint8Array(current.data.subarray(0, retiredSize));
    svm.setAccount(yieldAccount, { ...current, data: retired });
    const setRecipient = async () => connection.sendTransaction(await program.methods
      .setYieldRecipient({ tokenKind: { srlp: {} }, recipient: Keypair.generate().publicKey })
      .accounts({
        market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint, lpMint: fixture.srlpMint,
        yieldAccount, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      })
      .transaction(), [payer]);
    let failure: unknown;
    try { await setRecipient(); } catch (caught) { failure = caught; }
    expect(String(failure)).to.include("AccountDidNotDeserialize");
    expect(Buffer.from(svm.getAccount(yieldAccount)!.data).equals(Buffer.from(retired))).to.equal(true);
  });

  it("lets the configured recipient harvest srLP yield without the owner's signature", async function () {
    const fixture = await addBalancedLiquidity(48);
    const recipientSigner = Keypair.generate();
    const recipient = recipientSigner.publicKey;
    await connection.requestAirdrop(recipient, LAMPORTS_PER_SOL);
    const recipientBaseAccount = await createAccount(
      connection as any,
      payer,
      fixture.baseMint,
      recipient
    );
    const baseYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.srlpMint,
      fixture.baseMint,
      "srlp"
    )[0];

    const setRecipientTx = await program.methods
      .setYieldRecipient({
        tokenKind: { srlp: {} },
        recipient,
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        lpMint: fixture.srlpMint,
        yieldAccount: baseYieldAccount,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(setRecipientTx, [payer]);
    trackV2Instruction("setYieldRecipient", this.test?.title);

    await swapBaseForQuote(fixture);

    const claimTx = await program.methods
      .harvest({
        tokenKind: { srlp: {} },
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        caller: recipient,
        assetMint: fixture.baseMint,
        lpMint: fixture.srlpMint,
        ownerLpAccount: fixture.ownerSrlpAccount,
        reserveVault: fixture.baseReserveVault,
        recipientAssetAccount: recipientBaseAccount,
        yieldAccount: baseYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    claimTx.feePayer = recipient;
    await connection.sendTransaction(claimTx, [recipientSigner]);
    expect(cpiEvent(claimTx, "yieldClaimed").metadata.signer.equals(recipient)).to.equal(true);
    trackV2Instruction("harvest", this.test?.title);

    const recipientBalance = await getAccount(connection as any, recipientBaseAccount);
    const yieldClaimedEvent = cpiEvent(claimTx, "yieldClaimed");
    expect(recipientBalance.amount).to.equal(1n);
    expect(yieldClaimedEvent.recipientCredit.toString()).to.equal(recipientBalance.amount.toString());
    const reserveVault = await getAccount(connection as any, fixture.baseReserveVault);

    const account = svm.getAccount(fixture.market);
    expect(account).to.not.equal(null);
    const decoded = accountCoder.decode("Market", Buffer.from(account!.data)) as any;
    expect(decoded.base_side.fees.swap_fee_liability.toNumber()).to.equal(2);
    expect(decoded.base_side.fees.unallocated_swap_fee_liability.toNumber()).to.equal(0);
    expect(decoded.base_side.fees.swap_fee_custody_balance.toNumber()).to.equal(2);
    expect(reserveVault.amount).to.equal(
      BigInt(decoded.base_side.reserves.cash_reserve.toString()) +
        BigInt(decoded.base_side.fees.swap_fee_custody_balance.toString())
    );
  });

  for (const [index, { lpKind, assetTokenProgram }] of [
    { lpKind: "srlp", assetTokenProgram: TOKEN_PROGRAM_ID },
    { lpKind: "base hLP", assetTokenProgram: TOKEN_PROGRAM_ID },
    { lpKind: "quote hLP", assetTokenProgram: TOKEN_PROGRAM_ID },
    { lpKind: "base hLP", assetTokenProgram: TOKEN_2022_PROGRAM_ID },
  ].entries()) {
    const assetProgramName = assetTokenProgram.equals(TOKEN_PROGRAM_ID) ? "SPL Token" : "Token-2022";
    it(`separates owner, recipient, and harvest authority for ${lpKind} in ${assetProgramName}`, async function () {
      const fixture = await addBalancedLiquidity(180 + index, marketConfig(), undefined, 6, assetTokenProgram);
      const keeper = Keypair.generate();
      await connection.requestAirdrop(keeper.publicKey, LAMPORTS_PER_SOL);
      let lpMint = fixture.srlpMint;
      let ownerLpAccount = fixture.ownerSrlpAccount;
      const tokenKind = lpKind === "srlp" ? "srlp" : "hlp";
      if (lpKind === "base hLP") {
        lpMint = fixture.baseHlpMint;
        ownerLpAccount = (await openBaseHedge(fixture)).ownerBaseHlpAccount;
      } else if (lpKind === "quote hLP") {
        lpMint = fixture.quoteHlpMint;
        ownerLpAccount = (await openQuoteHedge(fixture)).ownerQuoteHlpAccount;
      }
      const yieldAccount = deriveYieldAccountAddress(
        fixture.market, payer.publicKey, lpMint, fixture.baseMint, tokenKind
      )[0];
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP minted in a slot earns swap fees from the next slot.
      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.

      const buildClaim = async (recipientAssetAccount: PublicKey, caller: Keypair) => {
        // Repeated claims must exercise current permissions, not replay rejection.
        svm.expireBlockhash();
        const tx = await program.methods
          .harvest({ tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} } })
          .accounts({
            market: fixture.market,
            owner: payer.publicKey,
            caller: caller.publicKey,
            assetMint: fixture.baseMint,
            lpMint,
            ownerLpAccount,
            reserveVault: fixture.baseReserveVault,
            recipientAssetAccount,
            yieldAccount,
            tokenProgram: TOKEN_PROGRAM_ID,
            token2022Program: TOKEN_2022_PROGRAM_ID,
            eventAuthority: eventAuthority(),
            program: DUSK_PROGRAM_ID,
          })
          .transaction();
        tx.feePayer = caller.publicKey;
        return tx;
      };
      const keeperAssetAccount = await createAccount(
        connection as any, payer, fixture.baseMint, keeper.publicKey, undefined, undefined, assetTokenProgram
      );
      // Naming the correct token owner is insufficient: the destination must
      // also be that recipient's canonical ATA.
      const noncanonicalOwnerAccount = await createAccount(
        connection as any, payer, fixture.baseMint, payer.publicKey, Keypair.generate(), undefined, assetTokenProgram
      );
      const yieldBefore = Buffer.from(svm.getAccount(yieldAccount)!.data);
      const marketBefore = Buffer.from(svm.getAccount(fixture.market)!.data);
      for (const destination of [keeperAssetAccount, noncanonicalOwnerAccount]) {
        let rejection: unknown;
        try {
          await connection.sendTransaction(await buildClaim(destination, payer), [payer]);
        } catch (error) {
          rejection = error;
        }
        expect(String(rejection)).to.include("InvalidRecipient");
        expect(Buffer.from(svm.getAccount(yieldAccount)!.data).equals(yieldBefore)).to.equal(true);
        expect(Buffer.from(svm.getAccount(fixture.market)!.data).equals(marketBefore)).to.equal(true);
      }

      // Harvesting does not grant permission to rotate the payout. Strip the
      // owner signature meta to exercise the on-chain guard.
      const rotateTx = await program.methods
        .setYieldRecipient({
          tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} },
          recipient: keeper.publicKey,
        })
        .accounts({
          market: fixture.market,
          owner: payer.publicKey,
          assetMint: fixture.baseMint,
          lpMint,
          yieldAccount,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction();
      rotateTx.feePayer = keeper.publicKey;
      for (const instruction of rotateTx.instructions) {
        for (const account of instruction.keys) {
          if (account.pubkey.equals(payer.publicKey)) account.isSigner = false;
        }
      }
      let rotationRejection: unknown;
      try {
        await connection.sendTransaction(rotateTx, [keeper]);
      } catch (error) {
        rotationRejection = error;
      }
      expect(String(rotationRejection)).to.include("AccountNotSigner");
      expect(Buffer.from(svm.getAccount(yieldAccount)!.data).equals(yieldBefore)).to.equal(true);

      // A stranger cannot harvest, even to the correct destination. This is
      // the line between "designated" and "permissionless".
      let strangerRejection: unknown;
      try {
        await connection.sendTransaction(
          await buildClaim(fixture.ownerBaseAccount, keeper),
          [keeper]
        );
      } catch (error) {
        strangerRejection = error;
      }
      expect(String(strangerRejection)).to.include("InvalidSigner");
      expect(Buffer.from(svm.getAccount(yieldAccount)!.data).equals(yieldBefore)).to.equal(true);

      // Designate the keeper, with the owner's signature this time, and it
      // may then harvest to its own canonical account without the owner
      // signing the harvest itself.
      await connection.sendTransaction(
        await program.methods
          .setYieldRecipient({
            tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} },
            recipient: keeper.publicKey,
          })
          .accounts({
            market: fixture.market,
            owner: payer.publicKey,
            assetMint: fixture.baseMint,
            lpMint,
            yieldAccount,
            eventAuthority: eventAuthority(),
            program: DUSK_PROGRAM_ID,
          })
          .transaction(),
        [payer]
      );

      const balanceBefore = (await getAccount(connection as any, keeperAssetAccount, undefined, assetTokenProgram)).amount;
      const lpBefore = (await getAccount(
        connection as any, ownerLpAccount, undefined, TOKEN_2022_PROGRAM_ID
      )).amount;
      const claimTx = await buildClaim(keeperAssetAccount, keeper);
      expect(claimTx.instructions[0].keys.find(
        (account: { pubkey: PublicKey }) => account.pubkey.equals(payer.publicKey)
      )?.isSigner).to.equal(false);
      await connection.sendTransaction(claimTx, [keeper]);
      const credit = (await getAccount(connection as any, keeperAssetAccount, undefined, assetTokenProgram)).amount - balanceBefore;
      expect(credit > 0n).to.equal(true);
      expect((await getAccount(
        connection as any, ownerLpAccount, undefined, TOKEN_2022_PROGRAM_ID
      )).amount).to.equal(lpBefore);
      const event = cpiEvent(claimTx, "yieldClaimed");
      expect(event.owner.equals(payer.publicKey)).to.equal(true);
      expect(event.metadata.signer.equals(keeper.publicKey)).to.equal(true);
      expect(event.recipient.equals(keeper.publicKey)).to.equal(true);
      expect(BigInt(event.recipientCredit.toString())).to.equal(credit);
      const claimed = accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(yieldAccount)!.data)) as any;
      expect(claimed.accrued_swap_fee_amount.isZero()).to.equal(true);
      expect(claimed.accrued_interest_amount.isZero()).to.equal(true);
      expect(claimed.harvest_authority).to.equal(null);

      // Owner A keeps the LP, recipient B receives yield, and independent
      // keeper C only gets permission to trigger payment to B.
      const harvestCaller = Keypair.generate();
      const replacementCaller = Keypair.generate();
      for (const signer of [harvestCaller, replacementCaller]) {
        await connection.requestAirdrop(signer.publicKey, LAMPORTS_PER_SOL);
      }
      const callerAssetAccount = await createAccount(
        connection as any, payer, fixture.baseMint, harvestCaller.publicKey, undefined, undefined, assetTokenProgram
      );
      const noncanonicalRecipientAccount = await createAccount(
        connection as any, payer, fixture.baseMint, keeper.publicKey, Keypair.generate(), undefined, assetTokenProgram
      );
      const authorityAccounts = {
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        lpMint,
        yieldAccount,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      };
      const buildAuthorityUpdate = (harvestAuthority: PublicKey | null) => program.methods
        .setHarvestAuthority({
          tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} },
          harvestAuthority,
        })
        .accounts(authorityAccounts)
        .transaction();
      const assertRejected = async (tx: Transaction, signer: Keypair, errorName: string) => {
        const yieldSnapshot = Buffer.from(svm.getAccount(yieldAccount)!.data);
        const marketSnapshot = Buffer.from(svm.getAccount(fixture.market)!.data);
        let rejection: unknown;
        try {
          await connection.sendTransaction(tx, [signer]);
        } catch (error) {
          rejection = error;
        }
        expect(String(rejection)).to.include(errorName);
        expect(Buffer.from(svm.getAccount(yieldAccount)!.data).equals(yieldSnapshot)).to.equal(true);
        expect(Buffer.from(svm.getAccount(fixture.market)!.data).equals(marketSnapshot)).to.equal(true);
      };
      await assertRejected(await buildClaim(keeperAssetAccount, harvestCaller), harvestCaller, "InvalidSigner");
      await assertRejected(await buildAuthorityUpdate(PublicKey.default), payer, "InvalidArgument");

      const grantTx = await buildAuthorityUpdate(harvestCaller.publicKey);
      await connection.sendTransaction(grantTx, [payer]);
      trackV2Instruction("setHarvestAuthority", this.test?.title);
      const grantEvent = cpiEvent(grantTx, "harvestAuthorityUpdated");
      expect(grantEvent.owner.equals(payer.publicKey)).to.equal(true);
      expect(grantEvent.harvestAuthority.equals(harvestCaller.publicKey)).to.equal(true);
      expect(grantEvent.metadata.signer.equals(payer.publicKey)).to.equal(true);

      // Neither the recipient nor an authorized keeper can change either setting.
      for (const signer of [keeper, harvestCaller]) {
        for (const tx of [
          await buildAuthorityUpdate(replacementCaller.publicKey),
          await program.methods.setYieldRecipient({
            tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} },
            recipient: harvestCaller.publicKey,
          }).accounts(authorityAccounts).transaction(),
        ]) {
          tx.feePayer = signer.publicKey;
          for (const instruction of tx.instructions) {
            for (const account of instruction.keys) {
              if (account.pubkey.equals(payer.publicKey)) account.isSigner = false;
            }
          }
          await assertRejected(tx, signer, "AccountNotSigner");
        }
      }

      // Permissionless reinitialization cannot clear the owner's configuration.
      const configured = Buffer.from(svm.getAccount(yieldAccount)!.data);
      await initializeYieldAccounts(fixture, payer.publicKey, lpMint, tokenKind, true);
      expect(Buffer.from(svm.getAccount(yieldAccount)!.data).equals(configured)).to.equal(true);
      const quoteYieldAccount = deriveYieldAccountAddress(
        fixture.market, payer.publicKey, lpMint, fixture.quoteMint, tokenKind
      )[0];
      const quoteYield = accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(quoteYieldAccount)!.data)) as any;
      expect(quoteYield.harvest_authority).to.equal(null);

      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.
      for (const destination of [callerAssetAccount, fixture.ownerBaseAccount, noncanonicalRecipientAccount]) {
        await assertRejected(await buildClaim(destination, harvestCaller), harvestCaller, "InvalidRecipient");
      }
      const recipientBefore = (await getAccount(connection as any, keeperAssetAccount, undefined, assetTokenProgram)).amount;
      const delegatedTx = await buildClaim(keeperAssetAccount, harvestCaller);
      for (const identity of [payer.publicKey, keeper.publicKey]) {
        expect(delegatedTx.instructions[0].keys.find(
          (account: { pubkey: PublicKey }) => account.pubkey.equals(identity)
        )?.isSigner ?? false).to.equal(false);
      }
      await connection.sendTransaction(delegatedTx, [harvestCaller]);
      const delegatedCredit = (await getAccount(connection as any, keeperAssetAccount, undefined, assetTokenProgram)).amount - recipientBefore;
      expect(delegatedCredit > 0n).to.equal(true);
      expect((await getAccount(connection as any, callerAssetAccount, undefined, assetTokenProgram)).amount).to.equal(0n);
      expect((await getAccount(connection as any, ownerLpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(lpBefore);
      const delegatedEvent = cpiEvent(delegatedTx, "yieldClaimed");
      expect(delegatedEvent.owner.equals(payer.publicKey)).to.equal(true);
      expect(delegatedEvent.recipient.equals(keeper.publicKey)).to.equal(true);
      expect(delegatedEvent.metadata.signer.equals(harvestCaller.publicKey)).to.equal(true);
      expect(BigInt(delegatedEvent.recipientCredit.toString())).to.equal(delegatedCredit);

      // Rotation removes the previous caller, and changing the recipient keeps
      // the independent caller while making the new destination mandatory.
      await connection.sendTransaction(await buildAuthorityUpdate(replacementCaller.publicKey), [payer]);
      await assertRejected(await buildClaim(keeperAssetAccount, harvestCaller), harvestCaller, "InvalidSigner");
      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.
      await connection.sendTransaction(await buildClaim(keeperAssetAccount, replacementCaller), [replacementCaller]);
      await connection.sendTransaction(
        await program.methods.setYieldRecipient({
          tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} },
          recipient: payer.publicKey,
        }).accounts(authorityAccounts).transaction(),
        [payer]
      );
      await assertRejected(await buildClaim(keeperAssetAccount, replacementCaller), replacementCaller, "InvalidRecipient");
      await assertRejected(await buildClaim(fixture.ownerBaseAccount, keeper), keeper, "InvalidSigner");
      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.
      const ownerBefore = (await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetTokenProgram)).amount;
      await connection.sendTransaction(await buildClaim(fixture.ownerBaseAccount, replacementCaller), [replacementCaller]);
      expect((await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetTokenProgram)).amount > ownerBefore).to.equal(true);

      const revokeTx = await buildAuthorityUpdate(null);
      await connection.sendTransaction(revokeTx, [payer]);
      expect(cpiEvent(revokeTx, "harvestAuthorityUpdated").harvestAuthority).to.equal(null);
      const revoked = accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(yieldAccount)!.data)) as any;
      expect(revoked.harvest_authority).to.equal(null);
      expect(revoked.recipient.equals(payer.publicKey)).to.equal(true);
      await assertRejected(await buildClaim(fixture.ownerBaseAccount, replacementCaller), replacementCaller, "InvalidSigner");
      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.
      await connection.sendTransaction(await buildClaim(fixture.ownerBaseAccount, payer), [payer]);
      await connection.sendTransaction(
        await program.methods.setYieldRecipient({
          tokenKind: tokenKind === "srlp" ? { srlp: {} } : { hlp: {} },
          recipient: keeper.publicKey,
        }).accounts(authorityAccounts).transaction(),
        [payer]
      );
      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.
      const afterRevocation = (await getAccount(connection as any, keeperAssetAccount, undefined, assetTokenProgram)).amount;
      await connection.sendTransaction(await buildClaim(keeperAssetAccount, payer), [payer]);
      expect((await getAccount(connection as any, keeperAssetAccount, undefined, assetTokenProgram)).amount > afterRevocation).to.equal(true);
      await swapBaseForQuote(fixture, hlpSwapAccounts(fixture), 100_000, 1);
      svm.warpToSlot(svm.getClock().slot + 1n); // hLP swap fees reach holders in the next slot.
      await connection.sendTransaction(await buildClaim(keeperAssetAccount, keeper), [keeper]);
    });
  }

  it("checkpoints srLP yield accounts during a Token-2022 transfer hook", async function () {
    const fixture = await addBalancedLiquidity(58);
    const recipient = Keypair.generate().publicKey;
    const destinationSrlpAccount = await createToken2022Ata(fixture.srlpMint, recipient);
    const sourceBaseYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.srlpMint,
      fixture.baseMint,
      "srlp"
    )[0];
    const destinationBaseYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      recipient,
      fixture.srlpMint,
      fixture.baseMint,
      "srlp"
    )[0];
    const sourceQuoteYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      payer.publicKey,
      fixture.srlpMint,
      fixture.quoteMint,
      "srlp"
    )[0];
    const destinationQuoteYieldAccount = deriveYieldAccountAddress(
      fixture.market,
      recipient,
      fixture.srlpMint,
      fixture.quoteMint,
      "srlp"
    )[0];
    const validationAccount = deriveYieldTransferHookValidationAddress(fixture.srlpMint)[0];
    await connection.sendTransaction(
      new Transaction().add(
        SystemProgram.transfer({
          fromPubkey: payer.publicKey,
          toPubkey: validationAccount,
          lamports: Number(svm.minimumBalanceForRentExemption(0n)),
        })
      ),
      [payer]
    );
    expect(svm.getAccount(validationAccount)?.owner.toString()).to.equal(
      SystemProgram.programId.toString()
    );
    expect(await initializeLpTransferHook(fixture, fixture.srlpMint)).to.deep.equal(
      validationAccount
    );
    // An otherwise identical transaction signed against LiteSVM's unchanged
    // blockhash has the same signature and is rejected as AlreadyProcessed.
    // Rotate the blockhash so this call actually exercises program idempotency.
    svm.expireBlockhash();
    await initializeLpTransferHook(fixture, fixture.srlpMint);
    expect(svm.getAccount(validationAccount)?.owner.toString()).to.equal(DUSK_PROGRAM_ID.toString());

    const baseHlpValidationAccount = await initializeLpTransferHook(
      fixture,
      fixture.baseHlpMint
    );
    expect(svm.getAccount(baseHlpValidationAccount)?.owner.toString()).to.equal(
      DUSK_PROGRAM_ID.toString()
    );

    const metas = buildLpTransferHookAccountMetas({
      lpMint: fixture.srlpMint,
      market: fixture.market,
      sourceOwner: payer.publicKey,
      destinationOwner: recipient,
      baseMint: fixture.baseMint,
      quoteMint: fixture.quoteMint,
      tokenKind: "srlp",
    });

    expect(metas.map((meta) => meta.pubkey.toString())).to.deep.equal([
      fixture.market.toString(),
      fixture.baseMint.toString(),
      fixture.quoteMint.toString(),
      sourceBaseYieldAccount.toString(),
      destinationBaseYieldAccount.toString(),
      sourceQuoteYieldAccount.toString(),
      destinationQuoteYieldAccount.toString(),
      eventAuthority().toString(),
      DUSK_PROGRAM_ID.toString(),
      futarchyAuthority.toString(),
      validationAccount.toString(),
    ]);
    expect(metas.map((meta) => meta.isWritable)).to.deep.equal([
      true,
      false,
      false,
      true,
      true,
      true,
      true,
      false,
      false,
      false,
      false,
    ]);
    const selfTransferMetas = buildLpTransferHookAccountMetas({
      lpMint: fixture.srlpMint,
      market: fixture.market,
      sourceOwner: payer.publicKey,
      destinationOwner: payer.publicKey,
      baseMint: fixture.baseMint,
      quoteMint: fixture.quoteMint,
      tokenKind: "srlp",
    });
    expect(selfTransferMetas.map((meta) => meta.pubkey.toString())).to.deep.equal([
      fixture.market.toString(),
      fixture.baseMint.toString(),
      fixture.quoteMint.toString(),
      sourceBaseYieldAccount.toString(),
      sourceBaseYieldAccount.toString(),
      sourceQuoteYieldAccount.toString(),
      sourceQuoteYieldAccount.toString(),
      eventAuthority().toString(),
      DUSK_PROGRAM_ID.toString(),
      futarchyAuthority.toString(),
      validationAccount.toString(),
    ]);

    await initializeYieldAccounts(fixture, recipient, fixture.srlpMint, "srlp");
    // LiteSVM keeps one blockhash until explicitly rotated. A byte-identical
    // signed re-entry otherwise fails replay protection before reaching Dusk.
    svm.expireBlockhash();
    await initializeYieldAccounts(fixture, recipient, fixture.srlpMint, "srlp", true);
    await swapBaseForQuote(fixture);
    // Permissionless idempotent re-entry must not erase the source holder's
    // already-earned, not-yet-checkpointed interval.
    svm.expireBlockhash();
    await initializeYieldAccounts(fixture, payer.publicKey, fixture.srlpMint, "srlp", true);

    const transferIx = await createTransferCheckedWithTransferHookInstruction(
      connection as any,
      fixture.ownerSrlpAccount,
      fixture.srlpMint,
      destinationSrlpAccount,
      payer.publicKey,
      BigInt(10_000),
      6,
      [],
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const transferTx = new Transaction().add(transferIx);
    const externalHookMeasurement = await connection.sendTransactionMeasured(transferTx, [payer]);
    recordExternalTransferHookComputeUnits(externalHookMeasurement.computeUnits);
    expectLpTransferred(transferTx, {
      market: fixture.market,
      lpMint: fixture.srlpMint,
      tokenKind: 0,
      sourceOwner: payer.publicKey,
      destinationOwner: recipient,
      amount: 10_000n,
    });

    const sourceBaseYieldData = svm.getAccount(sourceBaseYieldAccount);
    const destinationBaseYieldData = svm.getAccount(destinationBaseYieldAccount);
    const sourceQuoteYieldData = svm.getAccount(sourceQuoteYieldAccount);
    const destinationQuoteYieldData = svm.getAccount(destinationQuoteYieldAccount);
    expect(sourceBaseYieldData).to.not.equal(null);
    expect(destinationBaseYieldData).to.not.equal(null);
    expect(sourceQuoteYieldData).to.not.equal(null);
    expect(destinationQuoteYieldData).to.not.equal(null);
    const sourceBaseYield = accountCoder.decode(
      "YieldAccount",
      Buffer.from(sourceBaseYieldData!.data)
    ) as any;
    const destinationBaseYield = accountCoder.decode(
      "YieldAccount",
      Buffer.from(destinationBaseYieldData!.data)
    ) as any;
    const sourceQuoteYield = accountCoder.decode(
      "YieldAccount",
      Buffer.from(sourceQuoteYieldData!.data)
    ) as any;
    const destinationQuoteYield = accountCoder.decode(
      "YieldAccount",
      Buffer.from(destinationQuoteYieldData!.data)
    ) as any;
    expect(sourceBaseYield.accrued_swap_fee_amount.toNumber()).to.equal(1);
    expect(destinationBaseYield.accrued_swap_fee_amount.toNumber()).to.equal(0);
    expect(sourceQuoteYield.accrued_swap_fee_amount.toNumber()).to.equal(0);
    expect(destinationQuoteYield.accrued_swap_fee_amount.toNumber()).to.equal(0);

    const sourceSrlpAfter = await getAccount(
      connection as any,
      fixture.ownerSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const destinationSrlpAfter = await getAccount(
      connection as any,
      destinationSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(sourceSrlpAfter.amount).to.equal(130_280n);
    expect(destinationSrlpAfter.amount).to.equal(10_000n);
  });

  it("reports LP transfers by self-CPI using the canonical fee-checkpoint accounts", async function () {
    const fixture = await addBalancedLiquidity(144);
    const hedge = await openBaseHedge(fixture);
    await initializeLpTransferHook(fixture, fixture.srlpMint);
    await initializeLpTransferHook(fixture, fixture.baseHlpMint);
    const recipient = Keypair.generate().publicKey;
    const recipientSrlpAccount = await createToken2022Ata(fixture.srlpMint, recipient);
    const recipientHlpAccount = await createToken2022Ata(fixture.baseHlpMint, recipient);
    await initializeYieldAccounts(fixture, recipient, fixture.srlpMint, "srlp");
    await initializeYieldAccounts(fixture, recipient, fixture.baseHlpMint, "hlp");
    const hookInvocation = `Program ${DUSK_PROGRAM_ID.toBase58()} invoke`;

    async function transferLp(mint: PublicKey, source: PublicKey, destination: PublicKey, amount: bigint) {
      svm.expireBlockhash();
      const tx = new Transaction().add(
        await createTransferCheckedWithTransferHookInstruction(
          connection as any,
          source,
          mint,
          destination,
          payer.publicKey,
          amount,
          6,
          [],
          undefined,
          TOKEN_2022_PROGRAM_ID
        )
      );
      const { signature, computeUnits } = await connection.sendTransactionMeasured(tx, [payer]);
      const logs: string[] = (svm.getTransaction(Buffer.from(signature, "base64")) as any).logs();
      return {
        computeUnits,
        hookInvoked: logs.some((log) => log.startsWith(hookInvocation)),
        transfers: cpiEvents(tx)
          .filter((event) => event.name === "lpTransferred")
          .map((event) => event.data),
      };
    }

    function expectTransfer(transfers: any[], lpMint: PublicKey, tokenKind: number, amount: bigint) {
      expect(transfers, "lpTransferred CPI event count").to.have.length(1);
      const [transfer] = transfers;
      expect(transfer.market.equals(fixture.market)).to.equal(true);
      expect(transfer.lpMint.equals(lpMint)).to.equal(true);
      expect(transfer.tokenKind).to.equal(tokenKind);
      expect(transfer.sourceOwner.equals(payer.publicKey)).to.equal(true);
      expect(transfer.destinationOwner.equals(recipient)).to.equal(true);
      expect(transfer.amount.toString()).to.equal(amount.toString());
    }

    const srlp = await transferLp(fixture.srlpMint, fixture.ownerSrlpAccount, recipientSrlpAccount, 10_000n);
    expectTransfer(srlp.transfers, fixture.srlpMint, 0, 10_000n);
    console.log(`    srLP transfer with the event layout: ${srlp.computeUnits.toLocaleString()} CU`);
    const hlp = await transferLp(fixture.baseHlpMint, hedge.ownerBaseHlpAccount, recipientHlpAccount, 1_000n);
    expectTransfer(hlp.transfers, fixture.baseHlpMint, 1, 1_000n);

    // A zero-amount transfer still runs the hook, which checkpoints both holders.
    const empty = await transferLp(fixture.srlpMint, fixture.ownerSrlpAccount, recipientSrlpAccount, 0n);
    expect(empty.hookInvoked).to.equal(true);
    expectTransfer(empty.transfers, fixture.srlpMint, 0, 0n);

    // Token-2022 settles a transfer to the same account before invoking hooks.
    const self = await transferLp(fixture.srlpMint, fixture.ownerSrlpAccount, fixture.ownerSrlpAccount, 1_000n);
    expect(self.hookInvoked).to.equal(false);
    expect(self.transfers).to.have.length(0);

    const balance = async (account: PublicKey) =>
      (await getAccount(connection as any, account, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    expect(await balance(recipientSrlpAccount)).to.equal(10_000n);
    expect(await balance(recipientHlpAccount)).to.equal(1_000n);


  });

  it("deposits collateral, borrows fixed quote debt, repays, and withdraws idle collateral", async function () {
    const fixture = await addBalancedLiquidity(49);
    const borrowPositionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, borrowPositionId)[0];
    const ownerBaseBefore = await getAccount(connection as any, fixture.ownerBaseAccount);
    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);

    const depositTx = await program.methods
      .depositCollateral({
        positionId: borrowPositionId,
        depositAmount: new BN(10_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(depositTx, [payer]);
    trackV2Instruction("depositCollateral", this.test?.title);
    const firstDeposit = expectCollateralDeposited(depositTx, borrowPosition);
    expect(firstDeposit.positionId.equals(borrowPositionId)).to.equal(true);
    expect(firstDeposit.auctionDebtAsset).to.equal(255);

    const capacityPreview = decodePreviewBorrowCapacityReturnData(
      await simulateReturnData(
        await program.methods
          .previewBorrowCapacity({
            collateralAmount: new BN(10_000),
            projectedBorrowAmount: new BN(5_000),
          })
          .accounts({
            market: fixture.market,
            collateralAssetMint: fixture.baseMint,
            debtAssetMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewBorrowCapacity", this.test?.title);

    expect(capacityPreview.collateralAsset).to.deep.equal({ base: {} });
    expect(capacityPreview.debtAsset).to.deep.equal({ quote: {} });
    expect(capacityPreview.collateralAmount.toNumber()).to.equal(10_000);
    expect(capacityPreview.maxDebtByHealth.toNumber()).to.be.greaterThanOrEqual(5_000);
    expect(capacityPreview.maxDebt.toNumber()).to.be.greaterThanOrEqual(5_000);
    expect(capacityPreview.projectedDebtAmount.toNumber()).to.equal(5_000);
    expect(capacityPreview.projectedHealthBps.toNumber()).to.be.greaterThanOrEqual(11_000);
    expect(capacityPreview.projectedGlobalHealthContribution.toNumber()).to.be.greaterThan(0);
    expect(capacityPreview.projectedGlobalMarketHealthBps.toNumber()).to.be.greaterThanOrEqual(11_000);
    expect(capacityPreview.projectedEffectiveExistingDebtNad.toString()).to.equal("0");
    expect(capacityPreview.maxCfBps).to.be.greaterThan(0);
    expect(capacityPreview.liquidationCfBps).to.be.greaterThanOrEqual(capacityPreview.maxCfBps);
    expect(capacityPreview.liquidationDebtPerCollateralPriceE18.gtn(0)).to.equal(true);

    const borrowTx = await program.methods
      .borrow({
        borrowAmount: new BN(5_000),
        minDebtAmountOut: new BN(5_000),
        minLiquidationCfBps: 8_500,
        referrer: null,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner: null,
        referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(borrowTx, [payer]);
    trackV2Instruction("borrow", this.test?.title);
    expect(expectDebtUpdated(borrowTx, borrowPosition).fixedQuoteShares.toString()).to.equal("5000");

    let ownerBase = await getAccount(connection as any, fixture.ownerBaseAccount);
    let ownerQuote = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerBase.amount).to.equal(ownerBaseBefore.amount - 10_000n);
    expect(ownerQuote.amount).to.equal(ownerQuoteBefore.amount + 5_000n);

    let positionAccount = svm.getAccount(borrowPosition);
    expect(positionAccount).to.not.equal(null);
    let position = accountCoder.decode("BorrowPosition", Buffer.from(positionAccount!.data)) as any;
    expect(position.base_collateral.toNumber()).to.equal(10_000);
    expect(position.fixed_quote_shares.toNumber()).to.equal(5_000);
    expect(position.global_health_base_contribution_for_quote_debt.toNumber()).to.be.greaterThan(0);

    // Existing-account quotes use the same share rounding and contribution
    // replacement as borrow/withdraw, rather than treating this debt as external.
    const positionCapacityTransaction = (change: anchor.BN, draw: anchor.BN | null, capacityKind = "borrow") =>
      program.methods.previewBorrowPositionCapacity({
        capacityKind: capacityKind === "borrow" ? { borrow: {} } : { withdraw: {} },
        collateralChange: change,
        projectedBorrowAmount: draw,
      }).accounts({
        market: fixture.market,
        borrowPosition,
        collateralAssetMint: fixture.baseMint,
        debtAssetMint: fixture.quoteMint,
      }).transaction() as Promise<Transaction>;
    const positionCapacity = decodePreviewBorrowPositionCapacityReturnData(
      await simulateReturnData(await positionCapacityTransaction(new BN(0), null))
    );
    trackV2Instruction("previewBorrowPositionCapacity", this.test?.title);
    expect(positionCapacity.owner.toBase58()).to.equal(payer.publicKey.toBase58());
    expect(positionCapacity.market.toBase58()).to.equal(fixture.market.toBase58());
    expect(positionCapacity.positionId.toBase58()).to.equal(borrowPositionId.toBase58());
    expect(positionCapacity.currentCollateralAmount.toString()).to.equal("10000");
    expect(positionCapacity.existingDebtAmount.toString()).to.equal("5000");
    expect(positionCapacity.maxBorrowAmount!.toNumber()).to.be.greaterThan(0);
    expect(positionCapacity.maxWithdrawAmount).to.equal(null);
    const withdrawalLimit = decodePreviewBorrowPositionCapacityReturnData(
      await simulateReturnData(await positionCapacityTransaction(new BN(0), new BN(0), "withdraw"))
    );
    expect(withdrawalLimit.maxBorrowAmount).to.equal(null);
    expect(withdrawalLimit.maxWithdrawAmount!.toNumber()).to.be.greaterThan(0);
    expect(positionCapacity.borrowAllowed).to.equal(true);
    expect(positionCapacity.projectedDebtAmount.toString()).to.equal(
      positionCapacity.existingDebtAmount.add(positionCapacity.maxBorrowAmount!).toString()
    );
    const overCapacity = decodePreviewBorrowPositionCapacityReturnData(
      await simulateReturnData(await positionCapacityTransaction(
        new BN(0), positionCapacity.maxBorrowAmount!.addn(1)
      ))
    );
    expect(overCapacity.borrowAllowed).to.equal(false);
    const withdrawalCapacity = decodePreviewBorrowPositionCapacityReturnData(
      await simulateReturnData(await positionCapacityTransaction(
        withdrawalLimit.maxWithdrawAmount!.neg(), new BN(0), "withdraw"
      ))
    );
    expect(withdrawalCapacity.collateralAmount.toString()).to.equal(
      new BN(10_000).sub(withdrawalLimit.maxWithdrawAmount!).toString()
    );
    expect(withdrawalCapacity.projectedDebtAmount.toString()).to.equal("5000");
    expect(withdrawalCapacity.maxWithdrawAmount!.toString()).to.equal("0");
    let excessiveWithdrawalRejected = false;
    try {
      await simulateReturnData(await positionCapacityTransaction(
        withdrawalLimit.maxWithdrawAmount!.addn(1).neg(), new BN(0), "withdraw"
      ));
    } catch (error) {
      excessiveWithdrawalRejected = String(error).includes("InsufficientMarketHealth");
    }
    expect(excessiveWithdrawalRejected).to.equal(true);

    // A submitted preview must never persist its hypothetical deposit, even
    // when a caller upgrades the account metas to writable in the transaction.
    const marketBeforePreview = Buffer.from(svm.getAccount(fixture.market)!.data);
    const positionBeforePreview = Buffer.from(svm.getAccount(borrowPosition)!.data);
    const depositPreviewTx = await positionCapacityTransaction(new BN(1_000), new BN(0));
    const depositPreview = decodePreviewBorrowPositionCapacityReturnData(
      await simulateReturnData(depositPreviewTx)
    );
    expect(depositPreview.collateralAmount.toString()).to.equal("11000");
    expect(depositPreview.projectedDebtAmount.toString()).to.equal("5000");
    expect(depositPreview.liquidationCfBps).to.equal(position.quote_liquidation_cf_bps);
    for (const instruction of depositPreviewTx.instructions) {
      for (const meta of instruction.keys) {
        expect(meta.isWritable).to.equal(false);
        expect(meta.isSigner).to.equal(false);
        if (meta.pubkey.equals(fixture.market) || meta.pubkey.equals(borrowPosition)) {
          meta.isWritable = true;
        }
      }
    }
    await connection.sendTransaction(depositPreviewTx, [payer]);
    expect(cpiEvents(depositPreviewTx)).to.have.length(0);
    expect(Buffer.from(svm.getAccount(fixture.market)!.data).equals(marketBeforePreview)).to.equal(true);
    expect(Buffer.from(svm.getAccount(borrowPosition)!.data).equals(positionBeforePreview)).to.equal(true);

    const debtMarketBefore = svm.getAccount(fixture.market);
    expect(debtMarketBefore).to.not.equal(null);
    const debtBefore = accountCoder.decode("Market", Buffer.from(debtMarketBefore!.data)) as any;
    const quoteBorrowIndexBefore = debtBefore.debt.quote_borrow_index_nad;
    const activeDebtAccrualSlot = svm.getClock().slot + 10_000n;
    svm.warpToSlot(activeDebtAccrualSlot);
    svm.expireBlockhash();

    const activeDebtSwapInput = new BN(1_000);
    const activeDebtSwapPreview = decodePreviewSwapReturnData(
      await simulateReturnData(
        await program.methods
          .previewSwap({ exactAssetIn: activeDebtSwapInput })
          .accounts({
            market: fixture.market,
            futarchyAuthority,
            assetInMint: fixture.baseMint,
            assetOutMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    const activeDebtMeasurement = await swapBaseForQuote(fixture, [], activeDebtSwapInput.toNumber(), 1);
    recordSwapComputeScenario("cpmm_active_debt", activeDebtMeasurement);
    const debtMarketAfter = svm.getAccount(fixture.market);
    expect(debtMarketAfter).to.not.equal(null);
    const debtAfter = accountCoder.decode("Market", Buffer.from(debtMarketAfter!.data)) as any;
    expect(debtAfter.debt.quote_borrow_index_nad.gt(quoteBorrowIndexBefore)).to.equal(true);
    expect(debtAfter.debt.quote_last_accrual_slot.toString()).to.equal(activeDebtAccrualSlot.toString());

    const positionPreview = decodePreviewBorrowPositionReturnData(
      await simulateReturnData(
        await program.methods
          .previewBorrowPosition()
          .accounts({
            market: fixture.market,
            borrowPosition,
            baseMint: fixture.baseMint,
            quoteMint: fixture.quoteMint,
          })
          .transaction()
      )
    ) as any;
    trackV2Instruction("previewBorrowPosition", this.test?.title);

    expect(positionPreview.owner.toString()).to.equal(payer.publicKey.toString());
    expect(positionPreview.positionId.toString()).to.equal(borrowPositionId.toString());
    expect(positionPreview.baseCollateral.toNumber()).to.equal(10_000);
    expect(positionPreview.fixedQuoteDebt.toNumber()).to.equal(5_000);
    expect(positionPreview.baseDebt.fixedDebt.toNumber()).to.equal(0);
    expect(positionPreview.quoteDebt.fixedDebt.toNumber()).to.equal(5_000);
    expect(positionPreview.quoteDebt.isLiquidatable).to.equal(false);
    expect(positionPreview.quoteDebt.liquidationRates).to.equal(null);

    const repayTx = await program.methods
      .repay({
        repayAmount: new BN(5_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner: null,
        referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(repayTx, [payer]);
    trackV2Instruction("repay", this.test?.title);
    expect(expectDebtUpdated(repayTx, borrowPosition).fixedQuoteShares.toString()).to.equal("0");

    const withdrawTx = await program.methods
      .withdrawCollateral({
        withdrawAmount: new BN(10_000),
        minAssetAmountOut: new BN(10_000),
        minLiquidationCfBps: 0,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(withdrawTx, [payer]);
    trackV2Instruction("withdrawCollateral", this.test?.title);
    // Withdrawing the last collateral closes the debt-free position.
    expect(expectCollateralWithdrawn(withdrawTx, borrowPosition).closed).to.equal(true);

    ownerBase = await getAccount(connection as any, fixture.ownerBaseAccount);
    ownerQuote = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerBase.amount).to.equal(
      ownerBaseBefore.amount - BigInt(activeDebtSwapInput.toString())
    );
    expect(ownerQuote.amount).to.equal(
      ownerQuoteBefore.amount + BigInt(activeDebtSwapPreview.amountOut.toString())
    );

    positionAccount = svm.getAccount(borrowPosition);
    expect(positionAccount).to.equal(null);

    const decoded = accountCoder.decode(
      "Market",
      Buffer.from(svm.getAccount(fixture.market)!.data)
    ) as any;
    expect(decoded.base_side.reserves.live_reserve.toString()).to.equal(
      activeDebtSwapPreview.reserveInLiveReserve.toString()
    );
    expect(decoded.quote_side.reserves.live_reserve.toString()).to.equal(
      activeDebtSwapPreview.reserveOutLiveReserve.toString()
    );
    expect(decoded.quote_side.reserves.cash_reserve.toString()).to.equal(
      activeDebtSwapPreview.reserveOutLiveReserve.toString()
    );
    expect(decoded.debt.fixed_quote_shares.toNumber()).to.equal(0);
  });

  it("binds borrow positions to the signing owner while allowing multiple position IDs", async function () {
    const fixture = await addBalancedLiquidity(253);
    const positionId = Keypair.generate().publicKey;
    const secondId = Keypair.generate().publicKey;
    const otherOwner = Keypair.generate().publicKey;
    const first = deriveBorrowPositionAddress(fixture.market, payer.publicKey, positionId)[0];
    const second = deriveBorrowPositionAddress(fixture.market, payer.publicKey, secondId)[0];
    const foreign = deriveBorrowPositionAddress(fixture.market, otherOwner, positionId)[0];
    expect(first.equals(second)).to.equal(false);
    expect(first.equals(foreign)).to.equal(false);

    const deposit = (borrowPosition: PublicKey, id: PublicKey) => program.methods
      .depositCollateral({ positionId: id, depositAmount: new BN(1) })
      .accounts({
        market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault, ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition, tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction();

    let rejected = false;
    try {
      await connection.sendTransaction(await deposit(foreign, positionId), [payer]);
    } catch {
      rejected = true;
    }
    expect(rejected).to.equal(true);
    expect(svm.getAccount(foreign)).to.equal(null);

    await connection.sendTransaction(await deposit(first, positionId), [payer]);
    await connection.sendTransaction(await deposit(second, secondId), [payer]);
    expect(svm.getAccount(first)).to.not.equal(null);
    expect(svm.getAccount(second)).to.not.equal(null);
  });

  it("quotes existing-position capacity with external debt at high raw-token scales", async function () {
    const fixture = await addBalancedLiquidity(252, marketConfig(), {
      baseDeposit: 1_000_000_000_000_000_000n,
      quoteDeposit: 2_000_000_000_000_000_000n,
      minSrlp: 1n,
      baseMint: 2_000_000_000_000_000_000n,
      quoteMint: 3_000_000_000_000_000_000n,
    });
    const positionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, positionId)[0];
    await connection.sendTransaction(await program.methods.depositCollateral({
      positionId, depositAmount: new BN("10000000000000000"),
    }).accounts({
      market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint,
      collateralVault: fixture.baseCollateralVault, ownerAssetAccount: fixture.ownerBaseAccount,
      borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    await connection.sendTransaction(await program.methods.borrow({
      borrowAmount: new BN("5000000000000000"), minDebtAmountOut: new BN("5000000000000000"),
      minLiquidationCfBps: 0, referrer: null,
    }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      debtAssetMint: fixture.quoteMint, collateralAssetMint: fixture.baseMint,
      reserveVault: fixture.quoteReserveVault, ownerDebtAccount: fixture.ownerQuoteAccount,
      borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    const externalPositionId = Keypair.generate().publicKey;
    const externalBorrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, externalPositionId)[0];
    await connection.sendTransaction(await program.methods.depositCollateral({
      positionId: externalPositionId, depositAmount: new BN("10000000000000000"),
    }).accounts({
      market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint,
      collateralVault: fixture.baseCollateralVault, ownerAssetAccount: fixture.ownerBaseAccount,
      borrowPosition: externalBorrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    await connection.sendTransaction(await program.methods.borrow({
      borrowAmount: new BN("5000000000000000"), minDebtAmountOut: new BN("5000000000000000"),
      minLiquidationCfBps: 0, referrer: null,
    }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      debtAssetMint: fixture.quoteMint, collateralAssetMint: fixture.baseMint,
      reserveVault: fixture.quoteReserveVault, ownerDebtAccount: fixture.ownerQuoteAccount,
      borrowPosition: externalBorrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    for (const capacityKind of [{ borrow: {} }, { withdraw: {} }]) {
      const quote = decodePreviewBorrowPositionCapacityReturnData(await simulateReturnData(
        await program.methods.previewBorrowPositionCapacity({
          capacityKind,
          collateralChange: new BN(0), projectedBorrowAmount: null,
        }).accounts({
          market: fixture.market, borrowPosition,
          collateralAssetMint: fixture.baseMint, debtAssetMint: fixture.quoteMint,
        }).transaction()
      ));
      expect(quote.existingDebtAmount.toString()).to.equal("5000000000000000");
      expect((quote.maxBorrowAmount ?? quote.maxWithdrawAmount)!.gt(new BN(0))).to.equal(true);
      expect(quote.borrowAllowed).to.equal(true);
      trackV2Instruction("previewBorrowPositionCapacity", this.test?.title);
    }
  });

  it("permissioned referrals accrue a capped DAO-interest share and remain claimable", async function () {
    // This test isolates referral permissions and revenue allocation. Keep the
    // annual accrual fixture at a fixed configured rate rather than letting
    // a seed-only market compound an uncapped scarcity rate for one year.
    const config = marketConfig();
    const fixture = await addBalancedLiquidity(69, config);
    const borrowPositionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, borrowPositionId)[0];

    const unlistedReferrer = Keypair.generate().publicKey;
    const unlistedPartner = deriveReferralPartnerAddress(unlistedReferrer)[0];
    const unlistedAccrual = deriveReferralAccrualAddress(
      unlistedPartner,
      fixture.market,
      fixture.quoteMint
    )[0];
    const unlistedInitTx = await program.methods
      .initializeReferralAccrual()
      .accounts({
        payer: payer.publicKey,
        referralPartner: unlistedPartner,
        market: fixture.market,
        assetMint: fixture.quoteMint,
        referralAccrual: unlistedAccrual,
        systemProgram: SystemProgram.programId,
      })
      .transaction();
    let unlistedRejected = false;
    try {
      await connection.sendTransaction(unlistedInitTx, [payer]);
    } catch {
      unlistedRejected = true;
    }
    expect(unlistedRejected).to.equal(true);

    const referralPartner = await configureReferralPartner(payer.publicKey, 7_500);
    const referralAccrual = await initializeReferralAccrual(
      payer.publicKey,
      fixture.market,
      fixture.quoteMint
    );
    await updateInterestRevenue(10_000, 2_500);

    const overCapTx = await program.methods
      .updateProtocolRevenue({
        swapBps: null,
        interestBps: null,
        maxReferralInterestShareBps: 10_001,
        protocolAuctionSplit: null,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    let overCapRejected = false;
    try {
      await connection.sendTransaction(overCapTx, [payer]);
    } catch {
      overCapRejected = true;
    }
    expect(overCapRejected).to.equal(true);

    const invalidPartner = Keypair.generate().publicKey;
    const invalidPartnerTx = await program.methods
      .configureReferralPartner({
        referrer: invalidPartner,
        interestShareBps: 10_001,
        active: true,
      })
      .accounts({
        authoritySigner: payer.publicKey,
        futarchyAuthority,
        referralPartner: deriveReferralPartnerAddress(invalidPartner)[0],
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    let invalidPartnerRejected = false;
    try {
      await connection.sendTransaction(invalidPartnerTx, [payer]);
    } catch {
      invalidPartnerRejected = true;
    }
    expect(invalidPartnerRejected).to.equal(true);

    const depositTx = await program.methods
      .depositCollateral({
        positionId: borrowPositionId,
        depositAmount: new BN(20_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(depositTx, [payer]);

    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);
    const borrowTx = await program.methods
      .borrow({
        borrowAmount: new BN(10_000),
        minDebtAmountOut: new BN(10_000),
        minLiquidationCfBps: 8_500,
        referrer: payer.publicKey,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(borrowTx, [payer]);

    const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerQuoteAfter.amount - ownerQuoteBefore.amount).to.equal(10_000n);
    let position = accountCoder.decode(
      "BorrowPosition",
      Buffer.from(svm.getAccount(borrowPosition)!.data)
    ) as any;
    expect(position.fixed_quote_shares.toNumber()).to.equal(10_000);
    expect(position.quote_referral_partner.toString()).to.equal(referralPartner.toString());
    expect(position.quote_referral_interest_share_bps).to.equal(2_500);

    const secondReferrer = Keypair.generate().publicKey;
    const secondPartner = await configureReferralPartner(secondReferrer, 2_000);
    const secondAccrual = await initializeReferralAccrual(
      secondReferrer,
      fixture.market,
      fixture.quoteMint
    );
    const rebindTx = await program.methods
      .borrow({
        borrowAmount: new BN(100),
        minDebtAmountOut: new BN(100),
        minLiquidationCfBps: 8_500,
        referrer: secondReferrer,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner: secondPartner,
        referralAccrual: secondAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    let rebindRejected = false;
    try {
      await connection.sendTransaction(rebindTx, [payer]);
    } catch {
      rebindRejected = true;
    }
    expect(rebindRejected).to.equal(true);

    operatorAtSlot(svm.getClock().slot + 10n * 432_000n);
    // Governance removes the markup before payment. The elapsed interval
    // still earns the old rate, and its partner commission remains payable.
    await updateInterestRevenue(0, 2_500);
    const repayTx = await program.methods
      .repay({ repayAmount: new BN(5_000) })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(repayTx, [payer]);
    const interestPayment = cpiEvent(repayTx, "borrowInterestPaid");
    expect(interestPayment.source).to.deep.equal({ credit: {} });
    expect(interestPayment.interestPaid.gt(new BN(0))).to.equal(true);
    const interestAccrual = cpiEvent(repayTx, "borrowInterestAccrued");
    expect(interestAccrual.creditInterest.gt(new BN(0))).to.equal(true);
    expect(interestAccrual.marginInterest.isZero()).to.equal(true);
    expect(interestAccrual.hlpInterest.isZero()).to.equal(true);

    let accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    // Measure the retired shares' lifetime markup independently of the pooled
    // fee cash collected in this payment. Any unfunded commission carries.
    const expectedCommission = (before: any, payment: any, pendingCommission: { wholeAtoms: bigint; fractionalUnits: bigint }) => {
      const after = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any;
      const market = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
      const burned = BigInt(before.fixed_quote_shares.toString()) - BigInt(after.fixed_quote_shares.toString());
      const basis = before.referral_debt_basis[1];
      const extra = BigInt(basis.extra.toString());
      const index = BigInt(market.quote_side.fees.ledger.protocol_borrow_index_q64.toString());
      const earned = (index - BigInt(basis.index_q64.toString())) * burned + (extra < burned ? extra : burned);
      return quoteReferralInterestShareWithCarry({
        interestPaid: payment.interestPaid,
        protocolInterestRevenue: payment.protocolInterestRevenue,
        interestShareBps: before.quote_referral_interest_share_bps,
        earnedProtocolQ64: earned,
        pendingCommission,
      });
    };
    const first = expectedCommission(position, interestPayment, { wholeAtoms: 0n, fractionalUnits: 0n });
    const accruedBeforeDeactivation = BigInt(accrual.amount.toString());
    expect(accruedBeforeDeactivation).to.equal(first.referralAmount);
    expect(BigInt(accrual.pending_commission.whole_atoms.toString())).to.equal(first.nextPendingCommission.wholeAtoms);
    expect(BigInt(accrual.pending_commission.fractional_units.toString())).to.equal(first.nextPendingCommission.fractionalUnits);
    expect(accruedBeforeDeactivation > 0n).to.equal(true);

    await configureReferralPartner(payer.publicKey, 7_500, false);
    const inactiveAccrualSetupTx = await program.methods
      .initializeReferralAccrual()
      .accounts({
        payer: payer.publicKey,
        referralPartner,
        market: fixture.market,
        assetMint: fixture.quoteMint,
        referralAccrual,
        systemProgram: SystemProgram.programId,
      })
      .transaction();
    await connection.sendTransaction(inactiveAccrualSetupTx, [payer]);

    const rejectedPositionId = Keypair.generate().publicKey;
    const rejectedPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, rejectedPositionId)[0];
    const rejectedDepositTx = await program.methods
      .depositCollateral({
        positionId: rejectedPositionId,
        depositAmount: new BN(2_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition: rejectedPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(rejectedDepositTx, [payer]);
    const inactiveNewBindingTx = await program.methods
      .borrow({
        borrowAmount: new BN(100),
        minDebtAmountOut: new BN(100),
        minLiquidationCfBps: 8_500,
        referrer: payer.publicKey,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition: rejectedPosition,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    let inactiveNewBindingRejected = false;
    try {
      await connection.sendTransaction(inactiveNewBindingTx, [payer]);
    } catch {
      inactiveNewBindingRejected = true;
    }
    expect(inactiveNewBindingRejected).to.equal(true);

    const ownerQuoteBeforeInactiveBorrow = await getAccount(
      connection as any,
      fixture.ownerQuoteAccount
    );
    const existingBoundBorrowAfterDeactivationTx = await program.methods
      .borrow({
        borrowAmount: new BN(100),
        minDebtAmountOut: new BN(100),
        minLiquidationCfBps: 8_500,
        referrer: null,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(existingBoundBorrowAfterDeactivationTx, [payer]);
    const ownerQuoteAfterInactiveBorrow = await getAccount(
      connection as any,
      fixture.ownerQuoteAccount
    );
    expect(
      ownerQuoteAfterInactiveBorrow.amount - ownerQuoteBeforeInactiveBorrow.amount
    ).to.equal(100n);
    position = accountCoder.decode(
      "BorrowPosition",
      Buffer.from(svm.getAccount(borrowPosition)!.data)
    ) as any;
    expect(position.quote_referral_interest_share_bps).to.equal(2_500);

    operatorAtSlot(svm.getClock().slot + 10n * 432_000n);
    const postDeactivationRepayTx = await program.methods
      .repay({ repayAmount: new BN(1_000) })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(postDeactivationRepayTx, [payer]);
    accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    const second = expectedCommission(position, cpiEvent(postDeactivationRepayTx, "borrowInterestPaid"), first.nextPendingCommission);
    const accruedAfterDeactivation = accruedBeforeDeactivation + second.referralAmount;
    expect(BigInt(accrual.pending_commission.whole_atoms.toString())).to.equal(second.nextPendingCommission.wholeAtoms);
    expect(BigInt(accrual.pending_commission.fractional_units.toString())).to.equal(second.nextPendingCommission.fractionalUnits);
    expect(BigInt(accrual.amount.toString())).to.equal(accruedAfterDeactivation);

    const rotatedRecipient = Keypair.generate().publicKey;
    const recipientTokenAccount = await createAccount(
      connection as any,
      payer,
      fixture.quoteMint,
      rotatedRecipient
    );
    const rotateTx = await program.methods
      .setReferralRecipient({ recipient: rotatedRecipient })
      .accounts({
        authority: payer.publicKey,
        referralPartner,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(rotateTx, [payer]);
    trackV2Instruction("setReferralRecipient", this.test?.title);

    const claimTx = await program.methods
      .claimReferralInterest()
      .accounts({
        market: fixture.market,
        authority: payer.publicKey,
        referralPartner,
        assetMint: fixture.quoteMint,
        referralAccrual,
        reserveVault: fixture.quoteReserveVault,
        recipientTokenAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(claimTx, [payer]);
    trackV2Instruction("claimReferralInterest", this.test?.title);

    expect((await getAccount(connection as any, recipientTokenAccount)).amount).to.equal(
      accruedAfterDeactivation
    );
    accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    expect(accrual.amount.toNumber()).to.equal(0);
    position = accountCoder.decode(
      "BorrowPosition",
      Buffer.from(svm.getAccount(borrowPosition)!.data)
    ) as any;
    expect(position.quote_referral_partner.toString()).to.equal(referralPartner.toString());
    expect(position.quote_referral_interest_share_bps).to.equal(2_500);
  });
  it("binds leverage referrals without changing debt and accrues on interest repayment", async function () {
    const fixture = await addBalancedLiquidity(70);
    await updateInterestRevenue(10_000, 5_000);
    const referralPartner = await configureReferralPartner(payer.publicKey, 5_000);
    const referralAccrual = await initializeReferralAccrual(
      payer.publicKey,
      fixture.market,
      fixture.quoteMint
    );

    const positionId = Keypair.generate().publicKey;
    const leveragePosition = deriveLeveragePositionAddress(fixture.market, payer.publicKey, positionId)[0];
    const leverageCollateralVault = deriveLeverageCollateralVaultAddress(
      fixture.market,
      fixture.baseMint
    )[0];
    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);
    const openTx = await program.methods
      .openLeverage({
        positionId,
        debtAsset: 1,
        marginAmount: new BN(1_000),
        multiplierBps: new BN(20_000),
        minCollateralOut: new BN(1),
        referrer: payer.publicKey,
        positionOwner: null,
        limitPriceE18: new BN(0),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        payer: payer.publicKey,
        leveragePosition,
        debtMint: fixture.quoteMint,
        collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault,
        collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        referralPartner,
        referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(openTx, [payer]);
    trackV2Instruction("openLeverage", this.test?.title);

    let position = accountCoder.decode(
      "LeveragePosition",
      Buffer.from(svm.getAccount(leveragePosition)!.data)
    ) as any;
    expect(position.debt_principal.toNumber()).to.equal(1_000);
    expect(position.debt_shares.toNumber()).to.equal(1_000);
    expect(position.referral_partner.toString()).to.equal(referralPartner.toString());
    expect(position.referral_interest_share_bps).to.equal(5_000);
    expect((await getAccount(connection as any, fixture.ownerQuoteAccount)).amount).to.equal(
      ownerQuoteBefore.amount - 1_000n
    );

    const increase = (minCollateralOut: number) => program.methods
      .increaseLeverage({ marginAmount: new BN(0),
        debtAsset: 1,
        debtAmount: new BN(100),
        minCollateralOut: new BN(minCollateralOut),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        positionOwner: payer.publicKey,
        leveragePosition,
        debtMint: fixture.quoteMint,
        collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault,
        collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        owner: payer.publicKey,
        ownerDebtAccount: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    // An increase names its worst fill too.
    let uncappedIncrease: unknown;
    try {
      await connection.sendTransaction(await increase(0), [payer]);
    } catch (error) {
      uncappedIncrease = error;
    }
    expect(String(uncappedIncrease)).to.include("InvalidArgument");
    const increaseTx = await increase(1);
    await connection.sendTransaction(increaseTx, [payer]);
    trackV2Instruction("increaseLeverage", this.test?.title);

    position = accountCoder.decode(
      "LeveragePosition",
      Buffer.from(svm.getAccount(leveragePosition)!.data)
    ) as any;
    expect(position.debt_principal.toNumber()).to.equal(1_100);
    expect(position.referral_partner.toString()).to.equal(referralPartner.toString());
    expect(position.referral_interest_share_bps).to.equal(5_000);
    let accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    expect(accrual.amount.toNumber()).to.equal(0);

    await configureReferralPartner(payer.publicKey, 1_000, false);
    advanceClockByYear();
    const addMarginTx = await program.methods
      .addLeverageMargin({
        debtAsset: 1,
        amount: new BN(500),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        positionOwner: payer.publicKey,
        leveragePosition,
        debtMint: fixture.quoteMint,
        collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        referralPartner,
        referralAccrual,
        owner: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(addMarginTx, [payer]);
    const interestPayment = cpiEvent(addMarginTx, "borrowInterestPaid");
    expect(interestPayment.source).to.deep.equal({ margin: {} });
    expect(interestPayment.interestPaid.gt(new BN(0))).to.equal(true);
    const interestAccrual = cpiEvent(addMarginTx, "borrowInterestAccrued");
    expect(interestAccrual.marginInterest.gt(new BN(0))).to.equal(true);
    expect(interestAccrual.creditInterest.isZero()).to.equal(true);
    expect(interestAccrual.hlpInterest.isZero()).to.equal(true);

    trackV2Instruction("addLeverageMargin", this.test?.title);

    accrual = accountCoder.decode(
      "ReferralAccrual",
      Buffer.from(svm.getAccount(referralAccrual)!.data)
    ) as any;
    expect(accrual.amount.toNumber()).to.be.greaterThan(0);
    const market = accountCoder.decode(
      "Market",
      Buffer.from(svm.getAccount(fixture.market)!.data)
    ) as any;
    expect(market.quote_side.fees.referral_interest_liability.toString()).to.equal(
      accrual.amount.toString()
    );
  });
  async function liquidationAccounts(f: Awaited<ReturnType<typeof addBalancedLiquidity>>, position: PublicKey,
    leverage: boolean, collateralVault: PublicKey, rewardAccount = f.ownerQuoteAccount, debtAsset = 1) {
    const debtTokenProgram = svm.getAccount(debtAsset === 1 ? f.quoteMint : f.baseMint)!.owner;
    return { market: f.market, borrowPosition: leverage ? null : position, leveragePosition: leverage ? position : null,
      collateralMint: debtAsset === 1 ? f.baseMint : f.quoteMint, debtMint: debtAsset === 1 ? f.quoteMint : f.baseMint, buyer: payer.publicKey, collateralVault,
      reserveVault: debtAsset === 1 ? f.quoteReserveVault : f.baseReserveVault,
      buyerCollateralAccount: debtAsset === 1 ? f.ownerBaseAccount : f.ownerQuoteAccount, buyerRefundAccount: rewardAccount,
      ownerDebtAccount: debtAsset === 1 ? f.ownerQuoteAccount : f.ownerBaseAccount,
      futarchyAuthority, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, debtTokenProgram };
  }

  async function executeEmergency(f: Awaited<ReturnType<typeof addBalancedLiquidity>>, position: PublicKey,
    leverage: boolean, collateralVault: PublicKey, rewardAccount = f.ownerQuoteAccount, full = true, slice?: anchor.BN) {
    const p = accountCoder.decode(leverage ? "LeveragePosition" : "BorrowPosition", Buffer.from(svm.getAccount(position)!.data)) as any;
    const accounts = await liquidationAccounts(f, position, leverage, collateralVault, rewardAccount);
    const tx = await program.methods.emergencyLiquidation({ debtAsset: 1,
      collateralDebit: slice ?? (leverage ? p.collateral_amount : p.base_collateral), full,
      minRewardCredit: new BN(0), minSwapOutput: new BN(0) }).accounts({ accounts,
        collateralReserveVault: f.baseReserveVault, instructions: SYSVAR_INSTRUCTIONS_PUBKEY,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).remainingAccounts(hlpSwapAccounts(f)).transaction();
    tx.instructions.unshift(ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }),
      ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
    const { computeUnits } = await connection.sendTransactionMeasured(tx, [payer]);
    return { tx, quote: cpiEvent(tx, "emergencyLiquidationSettled").quote, computeUnits };
  }

  async function executeFlash(f: Awaited<ReturnType<typeof addBalancedLiquidity>>, position: PublicKey,
    leverage: boolean, collateralVault: PublicKey, repayment: number, full = false, paymentAdjustment = 0n, debtAsset = 1) {
    const accounts = await liquidationAccounts(f, position, leverage, collateralVault, debtAsset === 1 ? f.ownerQuoteAccount : f.ownerBaseAccount, debtAsset);
    const preview = await program.methods.previewFlashLiquidation({ debtAsset, maxRepayment: new BN(repayment), full })
      .accounts(accounts).transaction();
    preview.instructions.unshift(ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }));
    const quote = program.coder.types.decode("flashLiquidationQuote", await simulateReturnData(preview)) as any;
    const session = PublicKey.findProgramAddressSync([Buffer.from("liquidation-session"), position.toBuffer()], DUSK_PROGRAM_ID)[0];
    const repaymentVault = PublicKey.findProgramAddressSync([Buffer.from("liquidation-payment"), position.toBuffer(), accounts.debtMint.toBuffer()], DUSK_PROGRAM_ID)[0];
    const common = { accounts, session, repaymentVault, instructions: SYSVAR_INSTRUCTIONS_PUBKEY,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID };
    const begin = await program.methods.beginFlashLiquidation({ position, debtAsset, maxRepayment: new BN(repayment),
      maxPayment: quote.payment, minCollateralCredit: quote.collateralCredit, minBuyerCredit: new BN(0), full, settleIndex: 4 })
      .accounts({ ...common, systemProgram: SystemProgram.programId }).instruction();
    const tokenFee = getTransferFeeConfig(await getMint(connection as any, accounts.debtMint, undefined, accounts.debtTokenProgram));
    const net = BigInt(quote.payment.toString()) + paymentAdjustment;
    const epochFee = tokenFee && (svm.getClock().epoch >= tokenFee.newerTransferFee.epoch
      ? tokenFee.newerTransferFee : tokenFee.olderTransferFee);
    const gross = epochFee ? grossLiquidationPayment(net, {
      basisPoints: epochFee.transferFeeBasisPoints, maximumFee: epochFee.maximumFee,
    }) : net;
    const payment = createTransferCheckedInstruction(accounts.buyerRefundAccount, accounts.debtMint, repaymentVault,
      payer.publicKey, gross, 6, [], accounts.debtTokenProgram);
    const settle = await program.methods.settleFlashLiquidation().accounts({ ...common, collateralReserveVault: null }).instruction();
    const tx = new Transaction().add(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }),
      ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }), begin, payment, settle);
    await connection.sendTransaction(tx, [payer]);
    return { tx, quote, event: cpiEvent(tx, "flashLiquidationSettled") };
  }

  // Rewrites the market account through its generated layout (it exceeds
  // Anchor's generic encoder buffer) and opens a new slot.
  function rewriteMarket(market: PublicKey, mutate: (decoded: any) => void) {
    const account = svm.getAccount(market)!;
    const decoded = accountCoder.decode("Market", Buffer.from(account.data)) as any;
    mutate(decoded);
    const body = Buffer.alloc(account.data.length - 8);
    const size = (accountCoder as any).accountLayouts.get("Market").layout.encode(decoded, body);
    const data = Buffer.concat([(accountCoder as any).accountDiscriminator("Market"), body.subarray(0, size)]);
    expect(data.length).to.equal(account.data.length);
    svm.setAccount(market, { ...account, data: new Uint8Array(data) });
    svm.warpToSlot(svm.getClock().slot + 1n);
    svm.expireBlockhash();
  }

  it("extends a market created before the hLP funding limit", async function () {
    const f = await addBalancedLiquidity(4401);
    const account = svm.getAccount(f.market)!;
    const full = account.data.length;
    // The hLP funding limit (114 bytes) and the oracle ceiling loss (16).
    const tail = 130;
    const before = accountCoder.decode("Market", Buffer.from(account.data)) as any;
    // The same market as an older program wrote it: without the limit, and
    // with rent for that size only.
    const old = Buffer.from(account.data).subarray(0, full - tail);
    svm.setAccount(f.market, {
      ...account,
      data: new Uint8Array(old),
      lamports: Number(svm.minimumBalanceForRentExemption(BigInt(old.length))),
    });
    svm.expireBlockhash();
    const refused = async (send: () => Promise<unknown>) => {
      try { await send(); } catch (error) { svm.expireBlockhash(); return String(error); }
      return "";
    };
    // This program cannot read it until it is extended.
    expect(await refused(() => swapBaseForQuote(f, [], 1_000, 1))).to.contain("3003");
    const extend = () => program.methods.extendMarket()
      .accounts({ market: f.market, payer: payer.publicKey })
      .transaction();
    await connection.sendTransaction(await extend(), [payer]);
    trackV2Instruction("extendMarket", this.test?.title);
    const after = svm.getAccount(f.market)!;
    expect(after.data.length).to.equal(full);
    expect(BigInt(after.lamports)).to.equal(svm.minimumBalanceForRentExemption(BigInt(full)));
    const decoded = accountCoder.decode("Market", Buffer.from(after.data)) as any;
    expect(decoded.hlp_funding_limit.max_daily_bps).to.equal(3_000);
    expect(decoded.hlp_funding_limit.base.borrowed_bucket.toString()).to.equal("0");
    expect(decoded.oracle_ceiling_loss.toString()).to.equal("0");
    // Once only, and the market trades again.
    svm.expireBlockhash();
    expect(await refused(async () => connection.sendTransaction(await extend(), [payer]))).to.contain("MarketAlreadyExtended");
    await swapBaseForQuote(f, [], 1_000, 1);
  });

  it("allows cash-backed hLP deposits even with an exhausted legacy daily budget", async function () {
    const unit = 1_000_000;
    const f = await addBalancedLiquidity(4402, marketConfig(), {
      baseDeposit: 1_000_000 * unit, quoteDeposit: 1_000_000 * unit,
      minSrlp: 1, baseMint: 3_000_000 * unit, quoteMint: 3_000_000 * unit,
    });
    const decode = () => accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(decode().hlp_funding_limit.max_daily_bps).to.equal(3_000);
    rewriteMarket(f.market, (market) => { market.hlp_funding_limit.max_daily_bps = 0; });
    await openBaseHedge(f, 50_000 * unit);
    expect(BigInt(decode().hlp_funding_limit.quote.borrowed_bucket.toString())).to.equal(0n);
    const capacityTx = async () => {
      svm.expireBlockhash();
      const tx = await program.methods.previewHlpDepositCapacity().accountsStrict({
        market: f.market, futarchyAuthority, baseMint: f.baseMint, quoteMint: f.quoteMint, targetHlpMint: f.baseHlpMint,
        oppositeHlpMint: f.quoteHlpMint,
      }).transaction();
      tx.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
      return tx;
    };
    const capacity = decodePreviewHlpDepositCapacityReturnData(await simulateReturnData(await capacityTx())) as any;
    expect(capacity.status).to.have.property("ready");
    const ceiling = BigInt(capacity.fundingLimitGross.toString());
    expect(ceiling > 50_000n * BigInt(unit)).to.equal(true);
    const measuredPreview = await connection.sendTransactionMeasured(await capacityTx(), [payer]);
    trackV2Instruction("previewHlpDepositCapacity", this.test?.title);
    expect(Number(measuredPreview.computeUnits) < 200_000, String(measuredPreview.computeUnits)).to.equal(true);
    svm.expireBlockhash();
    await openBaseHedge(f, Number(ceiling));
    const used = decodePreviewHlpDepositCapacityReturnData(await simulateReturnData(await capacityTx())) as any;
    expect(BigInt(used.fundingLimitNet.toString()) < BigInt(unit)).to.equal(true);
  });

  it("settles the vaults' funding before an hLP exit given both vaults' accounts", async function () {
    const unit = 1_000_000;
    const f = await addBalancedLiquidity(4403, marketConfig(), {
      baseDeposit: 1_000_000 * unit, quoteDeposit: 1_000_000 * unit,
      minSrlp: 1, baseMint: 3_000_000 * unit, quoteMint: 3_000_000 * unit,
    });
    const hedge = await openBaseHedge(f, 50_000 * unit);
    await openQuoteHedge(f, 50_000 * unit);
    // A month of funding accrues with no trade.
    svm.warpToSlot(svm.getClock().slot + 6_480_000n);
    svm.expireBlockhash();
    const owed = (market: any, vault: any, index: any) =>
      BigInt(vault.debt_shares.toString()) * BigInt(index.toString()) / 1_000_000_000n - BigInt(vault.debt_principal.toString());
    const hlp = (await getAccount(connection as any, hedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    // An hLP order's trigger reads the exit the order then makes with the same
    // accounts: with both vaults' accounts, the one that settles first. Without
    // them the exit exchanges its funding shortfall at the mark, as settling
    // does, instead of buying it on the curve: the two agree within a unit (a
    // settling rebuild pays its leftover to the holders' interest lane).
    const trigger = async (accounts: ReturnType<typeof hlpSwapAccounts>) => BigInt((decodePreviewHlpOrderTriggerReturnData(await simulateReturnData(
      await program.methods.previewHlpOrderTrigger({ targetAsset: 0, hlpAmount: new BN((hlp / 2n).toString()) })
        .accounts({ market: f.market }).remainingAccounts(accounts).transaction())) as any).principalNavPerTokenNad.toString());
    const settledNav = await trigger(hlpSwapAccounts(f));
    const saleNav = await trigger([]);
    trackV2Instruction("previewHlpOrderTrigger", this.test?.title);
    expect(saleNav >= settledNav - 1n && saleNav <= settledNav + 1n, `${saleNav} vs ${settledNav}`).to.equal(true);
    const baseBefore = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
    const exit = await program.methods
      .withdrawSingleSided({ hlpAmount: new BN((hlp / 2n).toString()), minTargetAmountOut: new BN(1) })
      .accounts({
        market: f.market, futarchyAuthority, owner: payer.publicKey,
        baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint, targetHlpMint: f.baseHlpMint,
        baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
        ownerTargetAccount: f.ownerBaseAccount, ownerHlpAccount: hedge.ownerBaseHlpAccount,
        hlpSrlpAccount: hedge.hlpSrlpAccount, baseYieldAccount: hedge.baseYieldAccount, quoteYieldAccount: hedge.quoteYieldAccount,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      })
      .remainingAccounts(hlpSwapAccounts(f))
      .transaction();
    exit.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
    const measured = await connection.sendTransactionMeasured(exit, [payer]);
    trackV2Instruction("withdrawSingleSided", this.test?.title);
    const rebalance = cpiEvent(measured.transaction, "hlpRebalanced");
    expect(rebalance).to.not.equal(undefined);
    const paid = cpiEvents(measured.transaction).filter((event) => event.name === "borrowInterestPaid");
    expect(paid.length).to.equal(2);
    const received = (await getAccount(connection as any, f.ownerBaseAccount)).amount - baseBefore;
    const quoted = settledNav * (hlp / 2n) / 1_000_000_000n;
    expect(received >= quoted && received - quoted <= (hlp / 2n) / 1_000_000_000n + 1n, `${received} vs ${quoted}`).to.equal(true);
    const after = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(owed(after, after.base_hlp_vault, after.debt.quote_borrow_index_nad) <= 1n).to.equal(true);
    expect(owed(after, after.quote_hlp_vault, after.debt.base_borrow_index_nad) <= 1n).to.equal(true);
    // The vaults' srLP accounts hold what the market records for them.
    for (const [vault, account] of [[after.base_hlp_vault, after.base_hlp_vault.srlp_vault], [after.quote_hlp_vault, after.quote_hlp_vault.srlp_vault]] as const) {
      const held = (await getAccount(connection as any, account, undefined, TOKEN_2022_PROGRAM_ID)).amount;
      expect(held.toString()).to.equal(vault.srlp_shares.toString());
    }
  });

  it("reconciles oracle-guided hLP withdrawals and transfer fees in both directions", async function () {
    const balance = async (key: PublicKey) =>
      (await getAccount(connection as any, key, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    for (const side of ["base", "quote"] as const) {
      const base = side === "base";
      const other = base ? "quote" : "base";
      const oracle = normalizedTestOracle(2_500);
      const f = await addBalancedLiquidity(base ? 1842 : 1843, marketConfig(), {
        baseDeposit: 150_010_000, quoteDeposit: 450_010_000, minSrlp: 1,
        baseMint: 1_000_000_000, quoteMint: 2_000_000_000,
      }, 6, TOKEN_2022_PROGRAM_ID, {
        base: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
        quote: await createTransferFeeMint(payer.publicKey, 6, 50, 10_000n),
      }, async (seeded) => oracle.publish(seeded), oracle.policy);
      const hedge = base ? await openBaseHedge(f, 10_000_000, undefined, oracle.metas)
                         : await openQuoteHedge(f, 10_000_000, undefined, oracle.metas);
      const receipt = "ownerBaseHlpAccount" in hedge ? hedge.ownerBaseHlpAccount : hedge.ownerQuoteHlpAccount;
      const wallet = base ? f.ownerBaseAccount : f.ownerQuoteAccount;
      const reserve = base ? f.baseReserveVault : f.quoteReserveVault;
      const state = () => accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
      const borrowed = (m: any) => BigInt(m[side + "_hlp_vault"].debt_principal.toString());
      const before = borrowed(state());
      const cash = await balance(reserve);
      const owned = await balance(wallet);
      const held = await balance(receipt);
      const burn = held / 2n;
      const exit = await program.methods
        .withdrawSingleSided({ hlpAmount: new BN(burn.toString()), minTargetAmountOut: new BN(1) })
        .accounts({
          market: f.market, futarchyAuthority, owner: payer.publicKey,
          baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
          targetHlpMint: base ? f.baseHlpMint : f.quoteHlpMint,
          baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
          ownerTargetAccount: wallet, ownerHlpAccount: receipt, hlpSrlpAccount: hedge.hlpSrlpAccount,
          baseYieldAccount: hedge.baseYieldAccount, quoteYieldAccount: hedge.quoteYieldAccount,
          tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        })
        .remainingAccounts([...hlpSwapAccounts(f), ...oracle.metas])
        .transaction();
      exit.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
      await connection.sendTransaction(exit, [payer]);
      const gross = cash - await balance(reserve);
      const net = await balance(wallet) - owned;
      const fee = (gross * 50n + 9_999n) / 10_000n;
      expect(net > 0n && gross > net, side).to.equal(true);
      expect(gross - net, side).to.equal(fee < 10_000n ? fee : 10_000n);
      expect(await balance(receipt), side).to.equal(held - burn);
      // The holder retires half the actual funding. Neither direction
      // should initialize an inventory balance just by burning receipts.
      const after = state();
      const remaining = borrowed(after);
      expect(remaining > 0n && remaining < before, side).to.equal(true);
      expect(remaining * 2n - before, side).to.be.oneOf([-1n, 0n, 1n]);
      expect(after.hlp_funding_limit[other].borrowed_bucket.toString()).to.equal("0");
    }
  });

  it("bundles the srLP deposit an hLP exit needs beside a pool emptied to the locked minimum", async function () {
    const unit = 1_000_000;
    const write = new DuskWrite(createDuskProgram({ provider: program.provider }));
    const sdk = new DuskHlpExits(createDuskProgram({ provider: program.provider }));
    const balance = async (account: PublicKey, tokenProgram = TOKEN_PROGRAM_ID) =>
      (await getAccount(connection as any, account, undefined, tokenProgram)).amount;
    const refused = async (transaction: Transaction) => {
      try { await connection.sendTransaction(transaction, [payer]); } catch (error) { svm.expireBlockhash(); return String(error); }
      return "";
    };
    const concentrated = marketConfig();
    concentrated.amm.peakAmplificationNad = new BN("4000000000");
    concentrated.amm.coreHalfWidthBps = 100;
    concentrated.amm.fadeWidthBps = 400;
    for (const [seed, config, name] of [[4404, marketConfig(), "CPMM"], [4405, concentrated, "concentrated"]] as const) {
      // A small first deposit seeds a small junior tranche. The depth comes
      // from a later deposit, which leaves with the creator's srLP once both
      // vaults are open, so only the locked minimum and junior stay beside them.
      const f = await addBalancedLiquidity(seed, config, {
        baseDeposit: 10 * unit, quoteDeposit: 10 * unit,
        minSrlp: 1, baseMint: 3_000_000 * unit, quoteMint: 3_000_000 * unit,
      });
      const lp = { market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
        ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount };
      await connection.sendTransaction(await write.addLiquidityTransaction({ ...lp,
        baseDepositAmount: 1_000_000 * unit, quoteDepositAmount: 1_000_000 * unit, minSrlpAmount: 1 }), [payer]);
      // The risk depths that size the day's hLP funding catch up with the deposit.
      svm.warpToSlot(svm.getClock().slot + 5_000n);
      svm.expireBlockhash();
      await swapBaseForQuote(f, [], 1_000, 1);
      standOutflowBalances(f.market);
      const hedge = await openBaseHedge(f, 5_000 * unit);
      await openQuoteHedge(f, 500 * unit);
      standOutflowBalances(f.market);
      await connection.sendTransaction(await write.removeLiquidityTransaction({ ...lp,
        srlpAmount: await balance(f.ownerSrlpAccount, TOKEN_2022_PROGRAM_ID), minBaseAmountOut: 0, minQuoteAmountOut: 0 }), [payer]);
      // About two days of funding accrue with no trade. The breaker would
      // spread a whole-vault exit over days, so half the vault leaves.
      svm.warpToSlot(svm.getClock().slot + 400_000n);
      svm.expireBlockhash();
      // The bundle advances 400,000 slots before adding liquidity. Keep
      // the elapsed decline from consuming the simulated exit room.
      standOutflowBalances(f.market, 20n);
      const fresh = name === "concentrated";
      if (fresh) {
        // Here the holder has never held srLP: no srLP account and no srLP
        // yield accounts, which the bundle creates.
        await connection.sendTransaction(new Transaction().add(createCloseAccountInstruction(
          f.ownerSrlpAccount, payer.publicKey, payer.publicKey, [], TOKEN_2022_PROGRAM_ID)), [payer]);
        for (const mint of [f.baseMint, f.quoteMint]) {
          svm.setAccount(deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, mint, "srlp")[0],
            { lamports: 0, data: new Uint8Array(0), owner: SystemProgram.programId, executable: false });
        }
      }
      const hlpAmount = await balance(hedge.ownerBaseHlpAccount, TOKEN_2022_PROGRAM_ID) / 2n;
      const exit = { hlpAmount, minTargetAmountOut: 1n };
      const options = {
        payer: payer.publicKey, owner: payer.publicKey, market: f.market, targetHlpMint: f.baseHlpMint,
        baseMint: f.baseMint, quoteMint: f.quoteMint,
        accounts: {
          futarchyAuthority, srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
          ownerTargetAccount: f.ownerBaseAccount, ownerHlpAccount: hedge.ownerBaseHlpAccount, hlpSrlpAccount: hedge.hlpSrlpAccount,
          tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        },
        ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount,
      } as any;

      // The plain exit is refused. With the vaults' srLP accounts its funding
      // settlement has no ordinary inventory to take the funding from; without
      // them the sale for it has no curve.
      const plain = await sdk.write.withdrawSingleSided(exit, options);
      expect(await refused(plain.transaction)).to.contain("InsufficientLiquidity");
      const bare = await program.methods
        .withdrawSingleSided({ hlpAmount: new BN(hlpAmount.toString()), minTargetAmountOut: new BN(1) })
        .accounts({ ...options.accounts, market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint,
          targetHlpMint: f.baseHlpMint, baseYieldAccount: hedge.baseYieldAccount, quoteYieldAccount: hedge.quoteYieldAccount })
        .transaction();
      bare.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
      expect(await refused(bare)).to.contain("DenominatorOverflow");

      const before = await sdk.plan(f.market);
      trackV2Instruction("previewMarket", this.test?.title);
      expect(before.plan.required).to.equal(true);
      expect(before.plan.ordinarySrlp).to.equal(0n);
      expect(before.plan.owedFunding.base > before.plan.ordinaryInventory.base).to.equal(true);
      expect(before.plan.owedFunding.quote > before.plan.ordinaryInventory.quote).to.equal(true);
      const built = await sdk.buildExit(exit, { ...options, recentBlockhash: (await connection.getLatestBlockhash()).blockhash });
      trackV2Instruction("previewAddLiquidity", this.test?.title);
      const unblock = built.unblock!;
      // Each side of the deposit carries twice the funding owed in it.
      expect(BigInt(unblock.deposit.baseReserveCredit.toString()) >= 2n * before.plan.owedFunding.base).to.equal(true);
      expect(BigInt(unblock.deposit.quoteReserveCredit.toString()) >= 2n * before.plan.owedFunding.quote).to.equal(true);
      expect(svm.getAccount(f.ownerSrlpAccount) === null).to.equal(fresh);
      const [base0, quote0, srlp0] = [await balance(f.ownerBaseAccount), await balance(f.ownerQuoteAccount),
        fresh ? 0n : await balance(f.ownerSrlpAccount, TOKEN_2022_PROGRAM_ID)];
      const measured = await connection.sendTransactionMeasured(built.transaction, [payer]);
      for (const instruction of ["addLiquidity", "withdrawSingleSided", "removeLiquidity"]) trackV2Instruction(instruction, this.test?.title);
      const bytes = built.transaction.serialize().length;
      console.log(`      ${name}${fresh ? ", new srLP holder" : ""}: unblocked hLP exit (deposit, exit, withdrawal) ${measured.computeUnits.toLocaleString()} CU, ${bytes} bytes, ${built.transaction.version} message`);
      expect(built.transaction.version).to.equal("legacy");
      expect(bytes).to.be.at.most(PACKET_DATA_SIZE);
      expect(measured.computeUnits < 1_400_000n).to.equal(true);

      const added = cpiEvent(built.transaction, "liquidityAdded");
      const closed = cpiEvent(built.transaction, "hlpClosed");
      const removed = cpiEvent(built.transaction, "liquidityRemoved");
      // The withdrawal burns exactly the srLP the deposit minted.
      expect(added.srlpAmount.toString()).to.equal(unblock.srlpAmount.toString());
      expect(removed.srlpAmount.toString()).to.equal(added.srlpAmount.toString());
      expect(await balance(f.ownerSrlpAccount, TOKEN_2022_PROGRAM_ID)).to.equal(srlp0);
      // The holder keeps the exit's payout and gets the deposit back, tilted
      // toward base by the quote funding the exit settled.
      const baseBack = BigInt(removed.baseOwnerCredit.toString()) - BigInt(added.baseReserveCredit.toString());
      const quoteBack = BigInt(removed.quoteOwnerCredit.toString()) - BigInt(added.quoteReserveCredit.toString());
      expect(await balance(f.ownerBaseAccount) - base0).to.equal(BigInt(closed.amountOut.toString()) + baseBack);
      expect(await balance(f.ownerQuoteAccount) - quote0).to.equal(quoteBack);
      expect(baseBack > 0n && quoteBack < 0n).to.equal(true);
      expect(BigInt(removed.baseOwnerCredit.toString()) >= unblock.minOut.base).to.equal(true);
      expect(BigInt(removed.quoteOwnerCredit.toString()) >= unblock.minOut.quote).to.equal(true);
      // At the mark the round trip loses at most the charge's ceiling and the
      // payout's floor: an atom of each asset each way (two measured).
      const mark = BigInt(before.preview.base.spotPriceE18.toString());
      const roundTrip = baseBack * mark / PRICE_SCALE + quoteBack;
      expect(roundTrip <= 0n && roundTrip >= -(2n + 2n * mark / PRICE_SCALE), `${roundTrip}`).to.equal(true);

      // Both vaults' funding is settled and the price is kept within an
      // exit's allowance: 3 atoms of each axis and 2 of the other on the
      // priced point, read through the refit (1e-8).
      const after = await sdk.plan(f.market);
      expect(after.plan.required).to.equal(false);
      expect(after.plan.owedFunding).to.deep.equal({ base: 0n, quote: 0n });
      const [spot0, spot1] = [mark, BigInt(after.preview.base.spotPriceE18.toString())];
      const allowance = 5n * PRICE_SCALE / after.plan.ordinaryInventory.base
        + 5n * PRICE_SCALE / after.plan.ordinaryInventory.quote + PRICE_SCALE / 100_000_000n;
      const drift = (spot1 > spot0 ? spot1 - spot0 : spot0 - spot1) * PRICE_SCALE / spot0;
      expect(drift <= allowance, `${drift} > ${allowance}`).to.equal(true);

      // With the funding paid, the rest of the vault exits plainly: the build
      // is exactly the plain exit.
      standOutflowBalances(f.market);
      const rest = await sdk.buildExit(exit, { ...options, recentBlockhash: (await connection.getLatestBlockhash()).blockhash });
      expect(rest.unblock).to.equal(undefined);
      expect(rest.instructions).to.deep.equal(rest.exit.transaction.instructions);
      await connection.sendTransactionMeasured(rest.transaction, [payer]);
      expect(await balance(hedge.ownerBaseHlpAccount, TOKEN_2022_PROGRAM_ID)).to.equal(0n);
    }
  });

  it("keeps price-free exits open after a liquidation records an interest deficit", async function () {
    const f = await addBalancedLiquidity(231);
    // B is a healthy quote borrower; A borrows 15% of the quote LP capital
    // against just enough collateral.
    const b = await protectionBorrow(f, 20_000, 500);
    const a = await protectionBorrow(f, 25_000, 30_000);
    // Debt grows twentyfold on every quote borrower: the index and the
    // live reserve move together, as accrual moves them, and the next
    // instruction credits the interest to quote holders.
    rewriteMarket(f.market, (market) => {
      const shares = BigInt(market.debt.fixed_quote_shares.toString());
      const index = BigInt(market.debt.quote_borrow_index_nad.toString());
      const nad = 1_000_000_000n;
      const accrued = (shares * index * 20n) / nad - (shares * index) / nad;
      market.debt.quote_borrow_index_nad = new BN((index * 20n).toString());
      market.quote_side.reserves.live_reserve = market.quote_side.reserves.live_reserve.add(new BN(accrued.toString()));
    });
    await connection.sendTransaction(await program.methods.depositCollateral({ positionId: b.positionId, depositAmount: new BN(1_000) }).accounts({
      market: f.market, owner: payer.publicKey, assetMint: f.baseMint, collateralVault: f.baseCollateralVault,
      ownerAssetAccount: f.ownerBaseAccount, borrowPosition: b.borrowPosition, tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    const ledgerOf = () => (accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any).quote_side.fees.ledger;
    expect(ledgerOf().credited.gtn(0)).to.equal(true);
    expect(ledgerOf().deficit.isZero()).to.equal(true);

    // A's debt is now far above its collateral. A full flash liquidation
    // writes off more than all quote LP capital: the settlement records the
    // deficit and its own finalizer runs on the wiped market.
    svm.expireBlockhash();
    await executeFlash(f, a.borrowPosition, false, f.baseCollateralVault, 0, true);
    const wiped = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(wiped.quote_side.fees.ledger.deficit.gtn(0)).to.equal(true);
    expect(wiped.base_side.fees.ledger.deficit.isZero()).to.equal(true);

    // Harvest (price-free prelude): credited interest is paid from the
    // remaining quote cash. The claim is far above the day's room, so it pays
    // the room and keeps the rest claimable: 1,000 atoms first, then the rest
    // once the room has refilled.
    const quoteYieldAccount = deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0];
    const harvestQuote = () => program.methods.harvest({ tokenKind: { srlp: {} } }).accounts({
      market: f.market, owner: payer.publicKey, caller: payer.publicKey, assetMint: f.quoteMint, lpMint: f.srlpMint,
      ownerLpAccount: f.ownerSrlpAccount, reserveVault: f.quoteReserveVault, recipientAssetAccount: f.ownerQuoteAccount,
      yieldAccount: quoteYieldAccount,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    squeezeOutflowRoom(f.market, 1, 1_000n);
    svm.expireBlockhash();
    const quoteBefore = (await getAccount(connection as any, f.ownerQuoteAccount)).amount;
    await connection.sendTransaction(await harvestQuote(), [payer]);
    expect((await getAccount(connection as any, f.ownerQuoteAccount)).amount - quoteBefore).to.equal(1_000n);
    const unpaid = accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(quoteYieldAccount)!.data)) as any;
    expect(BigInt(unpaid.accrued_interest_amount.toString()) > 0n).to.equal(true);
    standOutflowBalances(f.market);
    svm.expireBlockhash();
    await connection.sendTransaction(await harvestQuote(), [payer]);
    expect((await getAccount(connection as any, f.ownerQuoteAccount)).amount - quoteBefore > 1_000n).to.equal(true);

    // srLP exits (liquidity-change prelude and finalizer) pay the healthy
    // asset's principal and zero of the wiped asset's. An exit is cash-gated,
    // not health-gated: the first one runs while B's quote debt
    // still reads zero health under the 110% floor.
    const removeLiquidity = async (srlpAmount: number) => {
      const baseBefore = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
      await connection.sendTransaction(await program.methods.removeLiquidity({
        srlpAmount: new BN(srlpAmount), minBaseAmountOut: new BN(1), minQuoteAmountOut: new BN(0),
      }).accounts({
        market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
        baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, ownerBaseAccount: f.ownerBaseAccount,
        ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
        baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
        quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction(), [payer]);
      expect((await getAccount(connection as any, f.ownerBaseAccount)).amount > baseBefore).to.equal(true);
    };
    const quoteDebt = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(quoteDebt.debt.fixed_quote_shares.gtn(0)).to.equal(true);
    svm.expireBlockhash();
    await removeLiquidity(1_000);

    // Repayment and collateral moves (price-free and plain update preludes).
    // An indebted position cannot withdraw against the frozen price; repaid
    // in full, it withdraws.
    const repay = async (amount: number) => connection.sendTransaction(await program.methods.repay({ repayAmount: new BN(amount) }).accounts({
      market: f.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: f.quoteMint, collateralAssetMint: f.baseMint,
      reserveVault: f.quoteReserveVault, ownerDebtAccount: f.ownerQuoteAccount, borrowPosition: b.borrowPosition,
      referralPartner: null, referralAccrual: null, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    const withdraw = async () => connection.sendTransaction(await program.methods.withdrawCollateral({
      withdrawAmount: new BN(1_000), minAssetAmountOut: new BN(1_000), minLiquidationCfBps: 0,
    }).accounts({
      market: f.market, futarchyAuthority, owner: payer.publicKey, assetMint: f.baseMint, collateralVault: f.baseCollateralVault,
      ownerAssetAccount: f.ownerBaseAccount, borrowPosition: b.borrowPosition, tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    svm.expireBlockhash();
    await repay(1_000);
    await rejectsWith(withdraw, "InterestDeficit");
    svm.expireBlockhash();
    await repay(1_000_000);
    const repaid = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(b.borrowPosition)!.data)) as any;
    expect(repaid.fixed_quote_shares.isZero()).to.equal(true);
    svm.expireBlockhash();
    await withdraw();

    // A second srLP exit once no quote debt remains.
    svm.expireBlockhash();
    await removeLiquidity(10_000);

    // Swaps have no curve; new credit and new capital are refused.
    await rejectsWith(() => swapBaseForQuote(f, [], 1_000, 1), "InsufficientLiquidity");
    await rejectsWith(async () => connection.sendTransaction(await program.methods.borrow({
      borrowAmount: new BN(100), minDebtAmountOut: new BN(100), minLiquidationCfBps: 0, referrer: null,
    }).accounts({
      market: f.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: f.quoteMint, collateralAssetMint: f.baseMint,
      reserveVault: f.quoteReserveVault, ownerDebtAccount: f.ownerQuoteAccount, borrowPosition: b.borrowPosition,
      referralPartner: null, referralAccrual: null, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]), "InterestDeficit");
    await rejectsWith(async () => connection.sendTransaction(await program.methods.addLiquidity({
      baseDepositAmount: new BN(1_000), quoteDepositAmount: new BN(2_000), minSrlpAmount: new BN(0),
    }).accounts({
      market: f.market, futarchyAuthority, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint,
      srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
      ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
      baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]), "InterestDeficit");
    const after = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(after.quote_side.fees.ledger.deficit.toString()).to.equal(wiped.quote_side.fees.ledger.deficit.toString());
  });

  it("liquidates unhealthy fixed quote debt after collateral price moves", async function () {
    const liquidationConfig = marketConfig();
    const fixture = await addBalancedLiquidity(54, liquidationConfig);
    const borrowPositionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, borrowPositionId)[0];

    const depositTx = await program.methods
      .depositCollateral({
        positionId: borrowPositionId,
        depositAmount: new BN(10_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(depositTx, [payer]);

    const borrowTx = await program.methods
      .borrow({
        borrowAmount: new BN(14_500),
        minDebtAmountOut: new BN(14_500),
        minLiquidationCfBps: 8_500,
        referrer: null,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner: null,
        referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(borrowTx, [payer]);

    await swapBaseForQuote(fixture, [], 10_000, 1);
    const clock = svm.getClock();
    clock.slot += 10_000n;
    clock.unixTimestamp += 1_000n;
    svm.setClock(clock);

    const before = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount;
    const { quote, event } = await executeFlash(fixture, borrowPosition, false, fixture.baseCollateralVault, 1_000);
    expect(event.debtRepaid.toNumber()).to.be.within(999, 1000);
    expect(event.remainingDebt.gt(new BN(0))).to.equal(true);
    expect(event.fee.toNumber()).to.equal(Math.ceil(event.debtRepaid.toNumber() * 3 / 100));
    const after = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount;
    expect(after - before).to.equal(BigInt(quote.collateralCredit.toString()));
  });

  it("rejects liquidation after a deposit restores health without registration", async function () {
    const fixture = await addBalancedLiquidity(145, marketConfig());
    const borrowPositionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, borrowPositionId)[0];
    const depositCollateral = async (amount: number) => {
      svm.expireBlockhash();
      const tx = await program.methods
        .depositCollateral({ positionId: borrowPositionId, depositAmount: new BN(amount) })
        .accounts({
          market: fixture.market,
          owner: payer.publicKey,
          assetMint: fixture.baseMint,
          collateralVault: fixture.baseCollateralVault,
          ownerAssetAccount: fixture.ownerBaseAccount,
          borrowPosition,
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          systemProgram: SystemProgram.programId,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction();
      await connection.sendTransaction(tx, [payer]);
      return tx;
    };
    await depositCollateral(10_000);
    await connection.sendTransaction(
      await program.methods
        .borrow({ borrowAmount: new BN(14_500), minDebtAmountOut: new BN(14_500), minLiquidationCfBps: 8_500, referrer: null })
        .accounts({
          market: fixture.market,
          futarchyAuthority,
          owner: payer.publicKey,
          debtAssetMint: fixture.quoteMint,
          collateralAssetMint: fixture.baseMint,
          reserveVault: fixture.quoteReserveVault,
          ownerDebtAccount: fixture.ownerQuoteAccount,
          borrowPosition,
          referralPartner: null,
          referralAccrual: null,
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction(),
      [payer]
    );
    const letPricesSettle = () => {
      const clock = svm.getClock();
      clock.slot += 10_000n;
      clock.unixTimestamp += 1_000n;
      svm.setClock(clock);
      svm.expireBlockhash();
    };
    await swapBaseForQuote(fixture, [], 10_000, 1);
    letPricesSettle();
    const accounts = { market: fixture.market, borrowPosition, leveragePosition: null,
      collateralMint: fixture.baseMint, debtMint: fixture.quoteMint };
    const before = Buffer.from(svm.getAccount(borrowPosition)!.data);
    const healthTx = await program.methods.previewLiquidationHealth(1).accounts(accounts).transaction();
    const health = program.coder.types.decode("liquidationHealth", await simulateReturnData(healthTx)) as any;
    expect(health.debt.gt(new BN(0))).to.equal(true);
    expect(Buffer.from(svm.getAccount(borrowPosition)!.data).equals(before)).to.equal(true);
    await depositCollateral(50_000);

    let rejected = false;
    try { await executeFlash(fixture, borrowPosition, false, fixture.baseCollateralVault, 100); } catch { rejected = true; }
    expect(rejected).to.equal(true);
  });

  it("settles insolvent borrowing immediately through the emergency AMM waterfall", async function () {
    const fixture = await addBalancedLiquidity(81, marketConfig());
    const borrowPositionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, borrowPositionId)[0];

    const depositTx = await program.methods
      .depositCollateral({
        positionId: borrowPositionId,
        depositAmount: new BN(10_000),
      })
      .accounts({
        market: fixture.market,
        owner: payer.publicKey,
        assetMint: fixture.baseMint,
        collateralVault: fixture.baseCollateralVault,
        ownerAssetAccount: fixture.ownerBaseAccount,
        borrowPosition,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(depositTx, [payer]);

    const borrowTx = await program.methods
      .borrow({
        borrowAmount: new BN(14_500),
        minDebtAmountOut: new BN(14_500),
        minLiquidationCfBps: 8_500,
        referrer: null,
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        owner: payer.publicKey,
        debtAssetMint: fixture.quoteMint,
        collateralAssetMint: fixture.baseMint,
        reserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        borrowPosition,
        referralPartner: null,
        referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(borrowTx, [payer]);

    await swapBaseForQuote(fixture, [], 40_000, 30_000);
    const triggerClock = svm.getClock();
    triggerClock.slot += 10_000n;
    triggerClock.unixTimestamp += 1_000n;
    svm.setClock(triggerClock);

    // A one-atom donation lands after the liquidator priced the full sale;
    // the sale takes the live collateral instead of reverting.
    const priced = new BN((accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any)
      .base_collateral.toString());
    await connection.sendTransaction(await program.methods.donateCollateral({ depositAmount: new BN(1) }).accounts({
      market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint, collateralVault: fixture.baseCollateralVault,
      ownerAssetAccount: fixture.ownerBaseAccount, borrowPosition, tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    svm.expireBlockhash();

    const { tx, quote } = await executeEmergency(fixture, borrowPosition, false, fixture.baseCollateralVault,
      fixture.ownerQuoteAccount, true, priced);
    expect(quote.collateralDebit.toString()).to.equal(priced.addn(1).toString());
    expect(quote.loss.principalWrittenOff.gt(new BN(0))).to.equal(true);
    const swap = cpiEvent(tx, "swapExecuted");
    expect(swap.origin).to.deep.equal({ creditLiquidation: {} });
    const after = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any;
    expect(after.fixed_quote_shares.toString()).to.equal("0");
    expect(after.base_collateral.toString()).to.equal("0");
  });

  for (const debtAsset of [0, 1]) for (const concentrated of [false, true]) for (const assetProgram of [TOKEN_PROGRAM_ID, TOKEN_2022_PROGRAM_ID]) for (const transferFeeBps of assetProgram.equals(TOKEN_2022_PROGRAM_ID) ? [0, 50] : [0]) {
    it(`debt-funded leverage open, repay and close: side ${debtAsset}, concentrated ${concentrated}, token2022 ${assetProgram.equals(TOKEN_2022_PROGRAM_ID)}, transfer fee ${transferFeeBps}`, async function () {
      this.timeout(120_000);
      const config = marketConfig();
      if (concentrated) {
        config.amm.peakAmplificationNad = new BN("4000000000");
        config.amm.coreHalfWidthBps = 100;
        config.amm.fadeWidthBps = 400;
      }
      if (debtAsset === 1 && assetProgram.equals(TOKEN_PROGRAM_ID)) {
        config.startTime = new BN(svm.getClock().unixTimestamp.toString());
        config.amm.launchRateLimitAsset = 2;
        config.amm.launchRateLimitReferenceNad = new BN(100_000_000);
        config.amm.launchRateLimitIncrementBps = 10;
        config.amm.launchRateLimitMaxFeeBps = 100;
        config.amm.launchRateLimitDurationSeconds = new BN(3_600);
      }
      const fixture = await addBalancedLiquidity(190 + debtAsset + Number(concentrated) * 2, config, {
        baseDeposit: 1_000_000_000, quoteDeposit: 2_000_000_000, minSrlp: 1,
        baseMint: 5_000_000_000, quoteMint: 5_000_000_000,
      }, 6, assetProgram, transferFeeBps ? {
        base: await createTransferFeeMint(payer.publicKey, 6, transferFeeBps, 10_000n),
        quote: await createTransferFeeMint(payer.publicKey, 6, transferFeeBps, 10_000n),
      } : undefined);
      if (concentrated) {
        await openBaseHedge(fixture, 10_000_000);
        await openQuoteHedge(fixture, 20_000_000);
      }
      const remaining = concentrated ? hlpSwapAccounts(fixture) : [];
      const debtMint = debtAsset === 1 ? fixture.quoteMint : fixture.baseMint;
      const collateralMint = debtAsset === 1 ? fixture.baseMint : fixture.quoteMint;
      const ownerDebtAccount = debtAsset === 1 ? fixture.ownerQuoteAccount : fixture.ownerBaseAccount;
      const ownerCollateralAccount = debtAsset === 1 ? fixture.ownerBaseAccount : fixture.ownerQuoteAccount;
      const positionId = Keypair.generate().publicKey;
      const leveragePosition = deriveLeveragePositionAddress(fixture.market, payer.publicKey, positionId)[0];
      const leverageCollateralVault = deriveLeverageCollateralVaultAddress(fixture.market, collateralMint)[0];
      const common = {
        market: fixture.market, futarchyAuthority, leveragePosition, debtMint, collateralMint,
        debtReserveVault: debtAsset === 1 ? fixture.quoteReserveVault : fixture.baseReserveVault,
        collateralReserveVault: debtAsset === 1 ? fixture.baseReserveVault : fixture.quoteReserveVault,
        leverageCollateralVault, referralPartner: null, referralAccrual: null,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      };
      const balance = async (key: PublicKey) => (await getAccount(connection as any, key, undefined, assetProgram)).amount;
      const collateralBefore = await balance(ownerCollateralAccount);
      const debtBefore = await balance(ownerDebtAccount);
      const fee = getTransferFeeConfig(await getMint(connection as any, debtMint, undefined, assetProgram));
      const netDebt = (gross: bigint) => gross - (fee ? calculateEpochFee(fee, svm.getClock().epoch, gross) : 0n);
      const openArgs = { positionId, debtAsset, marginAmount: new BN(1_000_000),
        multiplierBps: new BN(20_000), minCollateralOut: new BN(1), referrer: null,
        positionOwner: null, limitPriceE18: new BN(0) };
      const openTx = (funding: PublicKey) => program.methods.openLeverage(openArgs)
        .accounts({ ...common, owner: payer.publicKey, payer: payer.publicKey, ownerDebtAccount: funding })
        .remainingAccounts(remaining).transaction();
      let rejected = false;
      try { await connection.sendTransaction(await openTx(ownerCollateralAccount), [payer]); }
      catch { rejected = true; }
      expect(rejected, "funding must use the debt mint").to.equal(true);
      expect(await balance(ownerCollateralAccount)).to.equal(collateralBefore);
      expect(await balance(ownerDebtAccount)).to.equal(debtBefore);
      expect(svm.getAccount(leveragePosition)).to.equal(null);

      const opened = await connection.sendTransactionMeasured(await openTx(ownerDebtAccount), [payer]);
      trackV2Instruction("openLeverage", this.test?.title);
      const open = cpiEvent(opened.transaction, "leveragePositionOpened");
      expect(BigInt(open.marginAmount.toString())).to.equal(netDebt(1_000_000n));
      expect(BigInt(open.swap.amountIn.toString())).to.equal(netDebt(1_000_000n) + BigInt(open.borrowedAmount.toString()));
      expect(await balance(ownerCollateralAccount)).to.equal(collateralBefore);
      expect(await balance(ownerDebtAccount)).to.equal(debtBefore - 1_000_000n);
      let collateral = BigInt(open.collateralAmount.toString());
      expect(await balance(leverageCollateralVault)).to.equal(collateral);
      const before = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      const repayment = await program.methods.repayLeverage({ debtAsset, amount: new BN(100_000) })
        .accounts({ ...common, positionOwner: payer.publicKey, owner: payer.publicKey, ownerDebtAccount })
        .transaction();
      await connection.sendTransaction(repayment, [payer]);
      trackV2Instruction("repayLeverage", this.test?.title);
      const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      expect(BigInt(after.debt_shares.toString()) < BigInt(before.debt_shares.toString())).to.equal(true);
      expect(after.collateral_amount.toString()).to.equal(before.collateral_amount.toString());
      expect(after.margin_terms).to.deep.equal(before.margin_terms);
      expect(await balance(leverageCollateralVault)).to.equal(collateral);
      expect(cpiEvents(repayment).filter((event) => event.name === "swapExecuted")).to.have.length(0);

      const closeAccounts = { ...common, positionOwner: payer.publicKey, authority: payer.publicKey,
        ownerDebtAccount,
        delegateFeeRecipient: null, delegateExecutorAccount: null,
        leverageDelegation: null, delegatedProgram: null };
      // Add-to-position uses measured debt-token funding plus explicit borrowing.
      const fund = (funding: PublicKey, minOut = new BN(1)) => program.methods.increaseLeverage({
        debtAsset, debtAmount: new BN(50_000), marginAmount: new BN(100_000), minCollateralOut: minOut,
      }).accounts({ ...common, owner: payer.publicKey, positionOwner: payer.publicKey, ownerDebtAccount: funding })
        .remainingAccounts(remaining).transaction();
      const walletBeforeFunding = await balance(ownerDebtAccount);
      const positionBeforeFunding = Buffer.from(svm.getAccount(leveragePosition)!.data);
      for (const invalid of [await fund(ownerCollateralAccount), await fund(ownerDebtAccount, new BN("18446744073709551615"))]) {
        rejected = false;
        try { await connection.sendTransaction(invalid, [payer]); } catch { rejected = true; }
        expect(rejected, "wrong funding or unmet output must roll back the deposit").to.equal(true);
        expect(await balance(ownerDebtAccount)).to.equal(walletBeforeFunding);
        expect(Buffer.from(svm.getAccount(leveragePosition)!.data).equals(positionBeforeFunding)).to.equal(true);
      }
      const fundedTx = await fund(ownerDebtAccount);
      await connection.sendTransaction(fundedTx, [payer]);
      const funded = cpiEvent(fundedTx, "leveragePositionUpdated");
      expect(BigInt(funded.ownerDebit.toString())).to.equal(100_000n);
      expect(BigInt(funded.swap.amountIn.toString())).to.equal(netDebt(100_000n) + 50_000n);
      expect(await balance(ownerDebtAccount)).to.equal(walletBeforeFunding - 100_000n);
      collateral = BigInt(funded.collateralAmount.toString());
      expect(await balance(leverageCollateralVault)).to.equal(collateral);
      trackV2Instruction("increaseLeverage", this.test?.title);

      // Owner partial closes repay a proportional slice and return net equity.
      const partialBefore = await balance(ownerDebtAccount);
      const positionBeforePartial = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      const partialTx = await program.methods.closeLeverage({ debtAsset, closeBps: 5000, minAmountOut: new BN(1) })
        .accounts(closeAccounts).remainingAccounts(remaining).transaction();
      await connection.sendTransaction(partialTx, [payer]);
      const partial = cpiEvent(partialTx, "leveragePositionUpdated");
      expect(BigInt(partial.collateralAmount.toString())).to.equal(collateral - collateral / 2n);
      expect(await balance(ownerDebtAccount) - partialBefore).to.equal(BigInt(partial.ownerCredit.toString()));
      expect(BigInt(partial.ownerCredit.toString()) > 0n).to.equal(true);
      expect(svm.getAccount(leveragePosition)).to.not.equal(null);
      // The sold half's opening margin is released, so a later delegated full
      // close cannot bill its executor incentive on margin already returned.
      const positionAfterPartial = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      const heldShare = (opening: { toString(): string }) => BigInt(opening.toString())
        * BigInt(positionAfterPartial.collateral_amount.toString()) / BigInt(positionBeforePartial.collateral_amount.toString());
      expect(BigInt(positionAfterPartial.margin_amount.toString())).to.equal(heldShare(positionBeforePartial.margin_amount));
      expect(BigInt(positionAfterPartial.open_notional.toString())).to.equal(heldShare(positionBeforePartial.open_notional));
      expect(BigInt(positionAfterPartial.margin_amount.toString()) < BigInt(positionBeforePartial.margin_amount.toString())).to.equal(true);
      collateral = BigInt(partial.collateralAmount.toString());

      // A bounded full debt repayment leaves a debt-free position and refunds excess.
      const reduce = (maxSurplus: anchor.BN) => program.methods.decreaseLeverage({
        debtAsset, collateralAmount: new BN((collateral * 4n / 5n).toString()), minRepayOut: new BN(1), maxSurplusOut: maxSurplus,
        minSurplusCredit: new BN(0),
      }).accounts({ ...common, positionOwner: payer.publicKey, owner: payer.publicKey, ownerDebtAccount })
        .remainingAccounts(remaining).transaction();
      const beforeReduce = Buffer.from(svm.getAccount(leveragePosition)!.data);
      const walletBeforeReduce = await balance(ownerDebtAccount);
      rejected = false;
      try { await connection.sendTransaction(await reduce(new BN(0)), [payer]); } catch { rejected = true; }
      expect(rejected, "a strict decrease cannot cash out unapproved surplus").to.equal(true);
      expect(Buffer.from(svm.getAccount(leveragePosition)!.data).equals(beforeReduce)).to.equal(true);
      expect(await balance(ownerDebtAccount)).to.equal(walletBeforeReduce);
      const reducedTx = await reduce(new BN("18446744073709551615"));
      await connection.sendTransaction(reducedTx, [payer]);
      const reduced = cpiEvent(reducedTx, "leveragePositionUpdated");
      expect(reduced.debtShares.toString()).to.equal("0");
      expect(reduced.debtAmount.toString()).to.equal("0");
      expect(await balance(ownerDebtAccount) - walletBeforeReduce).to.equal(BigInt(reduced.ownerCredit.toString()));
      collateral = BigInt(reduced.collateralAmount.toString());
      expect(await balance(leverageCollateralVault)).to.equal(collateral);
      const exposure = () => {
        const market = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
        return BigInt((debtAsset === 1 ? market.debt.leverage_base_collateral : market.debt.leverage_quote_collateral).toString());
      };
      expect(exposure()).to.equal(0n);
      trackV2Instruction("decreaseLeverage", this.test?.title);

      // Wallet-only add-to at 1x stays outside leveraged crowding totals.
      const unleveredAdd = await program.methods.increaseLeverage({ debtAsset, marginAmount: new BN(1000),
        debtAmount: new BN(0), minCollateralOut: new BN(1) })
        .accounts({ ...common, positionOwner: payer.publicKey, owner: payer.publicKey, ownerDebtAccount })
        .remainingAccounts(remaining).transaction();
      await connection.sendTransaction(unleveredAdd, [payer]);
      const unlevered = cpiEvent(unleveredAdd, "leveragePositionUpdated");
      expect(unlevered.debtShares.toString()).to.equal("0");
      expect(BigInt(unlevered.collateralAmount.toString()) > collateral).to.equal(true);
      collateral = BigInt(unlevered.collateralAmount.toString());
      expect(exposure()).to.equal(0n);
      expect(await balance(leverageCollateralVault)).to.equal(collateral);

      // Reborrowing after 1x restores ALL held collateral to the crowding total.
      const reborrow = await program.methods.increaseLeverage({ debtAsset, marginAmount: new BN(0),
        debtAmount: new BN(1000), minCollateralOut: new BN(1) })
        .accounts({ ...common, positionOwner: payer.publicKey, owner: payer.publicKey, ownerDebtAccount: null })
        .remainingAccounts(remaining).transaction();
      await connection.sendTransaction(reborrow, [payer]);
      const restarted = cpiEvent(reborrow, "leveragePositionUpdated");
      collateral = BigInt(restarted.collateralAmount.toString());
      expect(exposure()).to.equal(collateral);
      expect(BigInt(restarted.marginTerms.admissionEquityCollateralNad.toString()) > 0n).to.equal(true);

      if (transferFeeBps > 0) {
        // A repaid position supports owner partial and full closes as actual
        // token transfers, including transfer-fee payout and custody accounting.
        const repayAll = await program.methods.repayLeverage({ debtAsset, amount: new BN(2000) })
          .accounts({ ...common, positionOwner: payer.publicKey, owner: payer.publicKey, ownerDebtAccount })
          .transaction();
        await connection.sendTransaction(repayAll, [payer]);
        expect(cpiEvent(repayAll, "leveragePositionUpdated").debtShares.toString()).to.equal("0");
        // This repeats the earlier 50% close arguments on the updated state.
        svm.expireBlockhash();
        const unleveredClose = await program.methods.closeLeverage({ debtAsset, closeBps: 5000, minAmountOut: new BN(1) })
          .accounts(closeAccounts).remainingAccounts(remaining).transaction();
        const walletBefore = await balance(ownerDebtAccount);
        await connection.sendTransaction(unleveredClose, [payer]);
        const unleveredPartial = cpiEvent(unleveredClose, "leveragePositionUpdated");
        expect(unleveredPartial.debtShares.toString()).to.equal("0");
        expect(await balance(ownerDebtAccount) - walletBefore).to.equal(BigInt(unleveredPartial.ownerCredit.toString()));
        collateral = BigInt(unleveredPartial.collateralAmount.toString());
        expect(await balance(leverageCollateralVault)).to.equal(collateral);
        expect(exposure()).to.equal(0n);
      }

      const closeTx = (minimum: anchor.BN, payout = ownerDebtAccount) => program.methods.closeLeverage({ closeBps: 10_000, debtAsset, minAmountOut: minimum })
        .accounts({ ...closeAccounts, ownerDebtAccount: payout }).remainingAccounts(remaining).transaction();
      for (const tx of [await closeTx(new BN(0), ownerCollateralAccount), await closeTx(new BN("18446744073709551615"))]) {
        rejected = false;
        try { await connection.sendTransaction(tx, [payer]); } catch { rejected = true; }
        expect(rejected, "wrong payout mint or impossible minimum must revert").to.equal(true);
        expect(await balance(leverageCollateralVault)).to.equal(collateral);
        expect(svm.getAccount(leveragePosition)).to.not.equal(null);
      }
      const debtBeforeClose = await balance(ownerDebtAccount);
      const closed = await connection.sendTransactionMeasured(await closeTx(new BN(1)), [payer]);
      trackV2Instruction("closeLeverage", this.test?.title);
      const close = cpiEvent(closed.transaction, "leveragePositionClosed");
      expect(BigInt(close.collateralSold.toString())).to.equal(collateral);
      expect(await balance(ownerDebtAccount) - debtBeforeClose).to.equal(BigInt(close.residual.toString()));
      expect(await balance(ownerCollateralAccount)).to.equal(collateralBefore);
      expect(await balance(leverageCollateralVault)).to.equal(0n);
      expect(svm.getAccount(leveragePosition)).to.equal(null);
      expect(closed.computeUnits < LITESVM_COMPUTE_UNIT_LIMIT).to.equal(true);
    });
  }

  it("opens leverage through active concentrated hLP preparation", async function () {
    this.timeout(120_000);

    const config = marketConfig();
    config.amm.peakAmplificationNad = new BN("4000000000");
    config.amm.coreHalfWidthBps = 100;
    config.amm.fadeWidthBps = 400;
    const fixture = await addBalancedLiquidity(98, config, {
      baseDeposit: 100_000_000,
      quoteDeposit: 200_000_000,
      minSrlp: 1,
      baseMint: 500_000_000,
      quoteMint: 500_000_000,
    });
    const baseHedge = await openBaseHedge(fixture, 10_000_000);
    const quoteHedge = await openQuoteHedge(fixture, 20_000_000);
    const baseHlpSrlpBefore = await getAccount(
      connection as any,
      baseHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const quoteHlpSrlpBefore = await getAccount(
      connection as any,
      quoteHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const marketBeforeAccount = svm.getAccount(fixture.market);
    expect(marketBeforeAccount).to.not.equal(null);
    const marketBefore = accountCoder.decode(
      "Market",
      Buffer.from(marketBeforeAccount!.data)
    ) as any;
    const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount);

    // Keep the round-trip unwind inside the protocol's fixed 2% impact cap;
    // this fixture validates active-hLP integration rather than cap rejection.
    const marginAmount = 2_000_000;
    const notional = 4_000_000;
    // Spot and leveraged transactions have different cash policies.
    // Simulate the actual leverage action and check its full swap receipt.
    let preview: any;

    // A market open names its worst fill: no minimum out and no price limit
    // is refused before anything moves.
    let uncapped: unknown;
    try {
      await openQuoteDebtLeverage(
        fixture, marginAmount, hlpSwapAccounts(fixture), 20_000, 1, false, undefined,
        Keypair.generate().publicKey, 0
      );
    } catch (error) {
      uncapped = error;
    }
    expect(String(uncapped)).to.include("InvalidArgument");

    const { leveragePosition, leverageCollateralVault, measurement } =
      await openQuoteDebtLeverage(
        fixture,
        marginAmount,
        hlpSwapAccounts(fixture), 20_000, 1, false, undefined, Keypair.generate().publicKey, 1,
        event => { preview = event.swap; },
      );
    trackV2Instruction("openLeverage", this.test?.title);
    expect(measurement.computeUnits < LITESVM_COMPUTE_UNIT_LIMIT).to.equal(true);

    await expectLeverageSwap(measurement.transaction, "leveragePositionOpened", "leverageOpen");
    const openEvent = cpiEvent(measurement.transaction, "leveragePositionOpened");
    expect(openEvent.marginAmount.toString()).to.equal(marginAmount.toString());
    expect(openEvent.borrowedAmount.toString()).to.equal(marginAmount.toString());
    expect(openEvent.swap.assetInSide).to.equal(1);
    expect(openEvent.swap.amountIn.toString()).to.equal(notional.toString());
    for (const key of ["amountOut","amountInAfterFee","baseLiveReserve","quoteLiveReserve"]) {
      expect(openEvent.swap[key].toString(), key).to.equal(preview[key].toString());
    }

    const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerQuoteBefore.amount - ownerQuoteAfter.amount).to.equal(BigInt(marginAmount));
    const collateralVault = await getAccount(connection as any, leverageCollateralVault);
    expect(collateralVault.amount.toString()).to.equal(openEvent.collateralAmount.toString());
    const positionAccount = svm.getAccount(leveragePosition);
    expect(positionAccount).to.not.equal(null);
    const position = accountCoder.decode(
      "LeveragePosition",
      Buffer.from(positionAccount!.data)
    ) as any;
    expect(position.debt_principal.toString()).to.equal(marginAmount.toString());
    expect(position.collateral_amount.toString()).to.equal(openEvent.collateralAmount.toString());

    const marketAfterAccount = svm.getAccount(fixture.market);
    expect(marketAfterAccount).to.not.equal(null);
    const marketAfter = accountCoder.decode(
      "Market",
      Buffer.from(marketAfterAccount!.data)
    ) as any;
    expect(marketAfter.base_side.reserves.live_reserve.toString()).to.equal(
      openEvent.swap.baseLiveReserve.toString()
    );
    expect(marketAfter.quote_side.reserves.live_reserve.toString()).to.equal(
      openEvent.swap.quoteLiveReserve.toString()
    );
    const baseHlpSrlpAfter = await getAccount(
      connection as any,
      baseHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const quoteHlpSrlpAfter = await getAccount(
      connection as any,
      quoteHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(
      baseHlpSrlpAfter.amount !== baseHlpSrlpBefore.amount ||
        quoteHlpSrlpAfter.amount !== quoteHlpSrlpBefore.amount
    ).to.equal(true);
    expect(
      marketAfter.base_hlp_vault.debt_shares.toString() !==
        marketBefore.base_hlp_vault.debt_shares.toString() ||
        marketAfter.quote_hlp_vault.debt_shares.toString() !==
          marketBefore.quote_hlp_vault.debt_shares.toString()
    ).to.equal(true);
    expect(baseHlpSrlpAfter.amount.toString()).to.equal(
      marketAfter.base_hlp_vault.srlp_shares.toString()
    );
    expect(quoteHlpSrlpAfter.amount.toString()).to.equal(
      marketAfter.quote_hlp_vault.srlp_shares.toString()
    );

    const baseReserveVault = await getAccount(connection as any, fixture.baseReserveVault);
    const quoteReserveVault = await getAccount(connection as any, fixture.quoteReserveVault);
    expect(baseReserveVault.amount).to.equal(
      reserveCustody(marketAfter.base_side)
    );
    expect(quoteReserveVault.amount).to.equal(
      reserveCustody(marketAfter.quote_side)
    );

    // Realize nonzero isolated-debt interest after predictive hLP positioning.
    // The interest belongs to the srLP/hLP ownership snapshot above, not to
    // shares minted or burned while preparing this close.
    operatorAtSlot(svm.getClock().slot + 10n * 432_000n);
    const ownerQuoteBeforeClose = await getAccount(connection as any, fixture.ownerQuoteAccount);
    const closeTx = await program.methods
      .closeLeverage({ closeBps: 10_000,
        debtAsset: 1,
        minAmountOut: new BN(0),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        positionOwner: payer.publicKey,
        leveragePosition,
        debtMint: fixture.quoteMint,
        collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault,
        collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        delegateFeeRecipient: null,
        delegateExecutorAccount: null,
        referralPartner: null,
        referralAccrual: null,
        leverageDelegation: null,
        delegatedProgram: null,
        authority: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .remainingAccounts(hlpSwapAccounts(fixture))
      .transaction();
    const closeMeasurement = await connection.sendTransactionMeasured(closeTx, [payer]);
    trackV2Instruction("closeLeverage", this.test?.title);
    expect(closeMeasurement.computeUnits < LITESVM_COMPUTE_UNIT_LIMIT).to.equal(true);

    await expectLeverageSwap(closeMeasurement.transaction, "leveragePositionClosed", "leverageClose");
    const accrued = cpiEvents(closeMeasurement.transaction)
      .filter((event) => event.name === "borrowInterestAccrued");
    const quoteAccrual = accrued.find((event) => event.data.assetSide === 1)!.data;
    expect(quoteAccrual.creditInterest.isZero()).to.equal(true);
    expect(quoteAccrual.marginInterest.gt(new BN(0))).to.equal(true);
    expect(quoteAccrual.hlpInterest.gt(new BN(0))).to.equal(true);
    // The accrual credits holders and the operator and records the
    // protocol's unpaid share at once.
    expect(BigInt(quoteAccrual.protocolCredit.toString()) + BigInt(quoteAccrual.operatorCredit.toString())
      + BigInt(quoteAccrual.lpCredit.toString()) > 0n).to.equal(true);
    const closeEvent = cpiEvent(closeMeasurement.transaction, "leveragePositionClosed");
    expect(BigInt(closeEvent.interestPaid.toString()) > 0n).to.equal(true);
    const ownerQuoteAfterClose = await getAccount(connection as any, fixture.ownerQuoteAccount);
    expect(ownerQuoteAfterClose.amount - ownerQuoteBeforeClose.amount).to.equal(
      BigInt(closeEvent.residual.toString())
    );
    const paidEvents = cpiEvents(closeMeasurement.transaction)
      .filter((event) => event.name === "borrowInterestPaid" && event.data.assetSide === 1)
      .map((event) => event.data);
    expect(paidEvents.some((event) => "margin" in event.source)).to.equal(true);
    expect(paidEvents.some((event) => "hlp" in event.source)).to.equal(true);
    const grossInterestPaid = paidEvents.reduce((sum, event) => sum + BigInt(event.interestPaid.toString()), 0n);
    expect(grossInterestPaid >= BigInt(closeEvent.interestPaid.toString())).to.equal(true);
    const quoteProtocolPaid = paidEvents.reduce((sum, event) => sum + BigInt(event.protocolInterestRevenue.toString()), 0n);
    expect(svm.getAccount(leveragePosition)).to.equal(null);

    const afterCloseAccount = svm.getAccount(fixture.market);
    expect(afterCloseAccount).to.not.equal(null);
    const afterClose = accountCoder.decode(
      "Market",
      Buffer.from(afterCloseAccount!.data)
    ) as any;
    expect(afterClose.base_side.reserves.live_reserve.toString()).to.equal(
      closeEvent.swap.baseLiveReserve.toString()
    );
    expect(afterClose.quote_side.reserves.live_reserve.toString()).to.equal(
      closeEvent.swap.quoteLiveReserve.toString()
    );
    // Interest cash stays in the reserve vault; only the protocol's pooled
    // share of the payments is booked out of cash.
    const bookedQuoteProtocol = (market: any) => ["interest_protocol_fee_liability", "interest_buyback_fee_liability",
      "referral_interest_liability"].reduce((sum, field) => sum + BigInt(market.quote_side.fees[field].toString()), 0n);
    expect(bookedQuoteProtocol(afterClose) - bookedQuoteProtocol(marketAfter)).to.equal(quoteProtocolPaid);
    expect(afterClose.quote_side.fees.ledger.protocol_pending.toString()).to.equal("0");
    const baseHlpSrlpAfterClose = await getAccount(
      connection as any,
      baseHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    const quoteHlpSrlpAfterClose = await getAccount(
      connection as any,
      quoteHedge.hlpSrlpAccount,
      undefined,
      TOKEN_2022_PROGRAM_ID
    );
    expect(
      baseHlpSrlpAfterClose.amount.toString() !==
        marketAfter.base_hlp_vault.srlp_shares.toString() ||
        quoteHlpSrlpAfterClose.amount.toString() !==
          marketAfter.quote_hlp_vault.srlp_shares.toString()
    ).to.equal(true);
    expect(baseHlpSrlpAfterClose.amount.toString()).to.equal(
      afterClose.base_hlp_vault.srlp_shares.toString()
    );
    expect(quoteHlpSrlpAfterClose.amount.toString()).to.equal(
      afterClose.quote_hlp_vault.srlp_shares.toString()
    );

    const baseReserveVaultAfterClose = await getAccount(
      connection as any,
      fixture.baseReserveVault
    );
    const quoteReserveVaultAfterClose = await getAccount(
      connection as any,
      fixture.quoteReserveVault
    );
    expect(baseReserveVaultAfterClose.amount).to.equal(
      reserveCustody(afterClose.base_side)
    );
    expect(quoteReserveVaultAfterClose.amount).to.equal(
      reserveCustody(afterClose.quote_side)
    );

    // Margin interest credits ordinary srLP holders through the lane index.
    expect(BigInt(afterClose.quote_side.fees.interest_growth_index_q64.toString())
      > BigInt(marketAfter.quote_side.fees.interest_growth_index_q64.toString())).to.equal(true);
  });

  it("opens leverage, updates exposure, and manages delegated permissions", async function () {
    const fixture = await addBalancedLiquidity(62);
    // Admission runs after the tentative swap/exposure updates. A rejected
    // opening must roll back both accounting and physical token transfers.
    const rollbackAccounts = [fixture.market, fixture.baseReserveVault,
      fixture.quoteReserveVault, fixture.ownerQuoteAccount];
    const beforeRejectedOpen = rollbackAccounts.map((key) => Buffer.from(svm.getAccount(key)!.data));
    let rejection: unknown;
    try {
      await openQuoteDebtLeverage(fixture, 1_000, [], 200_000);
    } catch (error) {
      rejection = error;
    }
    expect(String(rejection)).to.include("LeverageInitialMarginTooLow");
    rollbackAccounts.forEach((key, index) => {
      expect(Buffer.from(svm.getAccount(key)!.data).equals(beforeRejectedOpen[index])).to.equal(true);
    });
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
    trackV2Instruction("openLeverage", this.test?.title);

    const positionAccount = svm.getAccount(leveragePosition);
    expect(positionAccount).to.not.equal(null);
    let position = accountCoder.decode("LeveragePosition", Buffer.from(positionAccount!.data)) as any;
    expect(position.owner.toString()).to.equal(payer.publicKey.toString());
    expect(position.market.toString()).to.equal(fixture.market.toString());
    expect(position.debt_asset).to.equal(1);
    expect(position.collateral_amount.toNumber()).to.be.greaterThan(0);
    expect(BigInt(position.debt_shares.toString()) > 0n).to.equal(true);
    expect(position.margin_terms.reference_collateral.toNumber()).to.be.greaterThan(0);
    expect(position.margin_terms.maintenance_rates_bps).to.deep.equal([700, 1200, 1700]);
    const termsAfterOpen = position.margin_terms;
    const marketExposure = () => {
      const decoded = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
      return BigInt(decoded.debt.leverage_base_collateral.toString());
    };
    expect(marketExposure()).to.equal(BigInt(position.collateral_amount.toString()));
    const collateralAfterOpen = position.collateral_amount.toNumber();
    const debtSharesAfterOpen = BigInt(position.debt_shares.toString());

    const addMarginTx = await program.methods
      .addLeverageMargin({
        debtAsset: 1,
        amount: new BN(100),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        positionOwner: payer.publicKey,
        leveragePosition,
        debtMint: fixture.quoteMint,
        collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        referralPartner: null,
        referralAccrual: null,
        owner: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(addMarginTx, [payer]);
    expect(cpiEvents(addMarginTx).filter((event) => event.name === "swapExecuted")).to.have.length(0);
    trackV2Instruction("addLeverageMargin", this.test?.title);

    let updatedPositionAccount = svm.getAccount(leveragePosition);
    expect(updatedPositionAccount).to.not.equal(null);
    position = accountCoder.decode(
      "LeveragePosition",
      Buffer.from(updatedPositionAccount!.data)
    ) as any;
    expect(position.margin_terms).to.deep.equal(termsAfterOpen);
    const debtSharesAfterAddMargin = BigInt(position.debt_shares.toString());
    expect(debtSharesAfterAddMargin < debtSharesAfterOpen).to.equal(true);

    // Standalone margin withdrawal is no longer a public program instruction.
    expect(program.idl.instructions.some((ix) => ix.name === "removeLeverageMargin")).to.equal(false);

    const increaseTx = await program.methods
      .increaseLeverage({ marginAmount: new BN(0),
        debtAsset: 1,
        debtAmount: new BN(100),
        minCollateralOut: new BN(1),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        positionOwner: payer.publicKey,
        leveragePosition,
        debtMint: fixture.quoteMint,
        collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault,
        collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        owner: payer.publicKey,
        ownerDebtAccount: null,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(increaseTx, [payer]);
    await expectLeverageSwap(increaseTx, "leveragePositionUpdated", "leverageIncrease");
    trackV2Instruction("increaseLeverage", this.test?.title);

    updatedPositionAccount = svm.getAccount(leveragePosition);
    expect(updatedPositionAccount).to.not.equal(null);
    position = accountCoder.decode(
      "LeveragePosition",
      Buffer.from(updatedPositionAccount!.data)
    ) as any;
    expect(position.collateral_amount.toNumber()).to.be.greaterThan(collateralAfterOpen);
    expect(marketExposure()).to.equal(BigInt(position.collateral_amount.toString()));
    const increaseEvent = cpiEvents(increaseTx).find((event) => event.name === "leveragePositionUpdated");
    expect(increaseEvent).to.not.equal(undefined);
    const obligationAfterIncrease = BigInt(position.margin_terms.admission_equity_collateral_nad.toString());
    const collateralAfterIncrease = position.collateral_amount.toNumber();

    const decreaseTx = await program.methods
      .decreaseLeverage({ maxSurplusOut: new BN(0), minSurplusCredit: new BN(0),
        debtAsset: 1,
        collateralAmount: new BN(25),
        minRepayOut: new BN(1),
      })
      .accounts({
        market: fixture.market,
        futarchyAuthority,
        positionOwner: payer.publicKey,
        leveragePosition,
        debtMint: fixture.quoteMint,
        collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault,
        collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        referralPartner: null,
        referralAccrual: null,
        owner: payer.publicKey,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(decreaseTx, [payer]);
    await expectLeverageSwap(decreaseTx, "leveragePositionUpdated", "leverageDecrease");
    trackV2Instruction("decreaseLeverage", this.test?.title);

    updatedPositionAccount = svm.getAccount(leveragePosition);
    expect(updatedPositionAccount).to.not.equal(null);
    position = accountCoder.decode(
      "LeveragePosition",
      Buffer.from(updatedPositionAccount!.data)
    ) as any;
    expect(position.collateral_amount.toNumber()).to.equal(collateralAfterIncrease - 25);
    expect(marketExposure()).to.equal(BigInt(collateralAfterIncrease - 25));
    const remainingObligation = (obligationAfterIncrease * BigInt(collateralAfterIncrease - 25)
      + BigInt(collateralAfterIncrease) - 1n) / BigInt(collateralAfterIncrease);
    expect(BigInt(position.margin_terms.admission_equity_collateral_nad.toString())).to.equal(remainingObligation);

    const leverageDelegation = deriveLeverageDelegationAddress(leveragePosition)[0];
    const delegatedProgram = Keypair.generate().publicKey;
    const createDelegationTx = await program.methods
      .createLeverageDelegation({
        debtAsset: 1,
        delegatedProgram,
        approvedActions: 1,
      })
      .accounts({
        market: fixture.market,
        leveragePosition,
        leverageDelegation,
        owner: payer.publicKey,
        systemProgram: SystemProgram.programId,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    const grantSlot = svm.getClock().slot;
    await connection.sendTransaction(createDelegationTx, [payer]);
    trackV2Instruction("createLeverageDelegation", this.test?.title);

    let delegationAccount = svm.getAccount(leverageDelegation);
    expect(delegationAccount).to.not.equal(null);
    let delegation = accountCoder.decode(
      "LeverageDelegation",
      Buffer.from(delegationAccount!.data)
    ) as any;
    expect(delegation.owner.toString()).to.equal(payer.publicKey.toString());
    expect(delegation.market.toString()).to.equal(fixture.market.toString());
    expect(delegation.position.toString()).to.equal(leveragePosition.toString());
    expect(delegation.debt_asset).to.equal(1);
    expect(delegation.delegated_program.toString()).to.equal(delegatedProgram.toString());
    expect(delegation.approved_actions).to.equal(1);

    const originalGrant = BigInt(delegation.grant_generation.toString());
    const updatedProgram = Keypair.generate().publicKey;
    const updateDelegationTx = await program.methods
      .updateLeverageDelegation({
        debtAsset: 1,
        delegatedProgram: updatedProgram,
        approvedActions: 1 | 2 | 4,
      })
      .accounts({
        market: fixture.market,
        leveragePosition,
        leverageDelegation,
        owner: payer.publicKey,
        eventAuthority: eventAuthority(),
        program: DUSK_PROGRAM_ID,
      })
      .transaction();
    await connection.sendTransaction(updateDelegationTx, [payer]);
    trackV2Instruction("updateLeverageDelegation", this.test?.title);

    delegationAccount = svm.getAccount(leverageDelegation);
    expect(delegationAccount).to.not.equal(null);
    delegation = accountCoder.decode(
      "LeverageDelegation",
      Buffer.from(delegationAccount!.data)
    ) as any;
    expect(delegation.delegated_program.toString()).to.equal(updatedProgram.toString());
    expect(delegation.approved_actions).to.equal(7);
    expect(BigInt(delegation.grant_generation.toString())).to.equal(originalGrant + 1n);

    const closeDelegationTx = await program.methods
      .closeLeverageDelegation({
        position: leveragePosition,
      })
      .accounts({
        leverageDelegation,
        owner: payer.publicKey,
      })
      .transaction();
    await connection.sendTransaction(closeDelegationTx, [payer]);
    trackV2Instruction("closeLeverageDelegation", this.test?.title);

    delegationAccount = svm.getAccount(leverageDelegation);
    expect(delegationAccount).to.equal(null);
    const replacementTx = new Transaction().add(
      ComputeBudgetProgram.setComputeUnitLimit({ units: 300_000 }), ...createDelegationTx.instructions,
    );
    await connection.sendTransaction(replacementTx, [payer]);
    const replacement = accountCoder.decode("LeverageDelegation", Buffer.from(svm.getAccount(leverageDelegation)!.data)) as any;
    expect(svm.getClock().slot).to.equal(grantSlot);
    expect(BigInt(replacement.grant_generation.toString())).to.equal(originalGrant + 2n);
  });

  for (const groupedUi of [false, true]) {
    it(`closes an owner-controlled leverage position${groupedUi ? " with grouped UI-amount assets" : ""}`, async function () {
      const assetProgram = groupedUi ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
      const fixture = await addBalancedLiquidity(63, marketConfig(), undefined, 6, assetProgram,
        groupedUi ? await createGroupedUiAssets() : undefined);
      if (groupedUi) {
        const quoteRawBefore = (await getAccount(connection as any, fixture.ownerQuoteAccount, undefined, assetProgram)).amount;
        const interestDisplayTx = new Transaction().add(createAmountToUiAmountInstruction(fixture.quoteMint, quoteRawBefore, assetProgram));
        const interestDisplayBefore = Number((await simulateReturnData(interestDisplayTx, assetProgram)).toString());
        advanceClockByYear();
        const interestDisplayAfter = Number((await simulateReturnData(interestDisplayTx, assetProgram)).toString());
        expect(interestDisplayAfter).to.be.greaterThan(interestDisplayBefore);
        expect((await getAccount(connection as any, fixture.ownerQuoteAccount, undefined, assetProgram)).amount).to.equal(quoteRawBefore);
        const rawBalanceBefore = (await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetProgram)).amount;
        const supplyBefore = (await getMint(connection as any, fixture.baseMint, undefined, assetProgram)).supply;
        const marketBefore = Buffer.from(svm.getAccount(fixture.market)!.data);
        const previewTx = await program.methods.previewSwap({ exactAssetIn: new BN(1_000) }).accounts({
          market: fixture.market, futarchyAuthority, assetInMint: fixture.baseMint, assetOutMint: fixture.quoteMint,
        }).transaction();
        const previewBefore = await simulateReturnData(previewTx);
        const displayTx = new Transaction().add(createAmountToUiAmountInstruction(fixture.baseMint, rawBalanceBefore, assetProgram));
        const displayBefore = (await simulateReturnData(displayTx, assetProgram)).toString();
        expect(Number(displayBefore)).to.equal(Number(rawBalanceBefore) * 2 / 1_000_000);
        await connection.sendTransaction(new Transaction().add(
          createUpdateMultiplierDataInstruction(fixture.baseMint, payer.publicKey, 4, svm.getClock().unixTimestamp, [], assetProgram),
          createUpdateRateInterestBearingMintInstruction(fixture.quoteMint, payer.publicKey, 1_000, [], assetProgram)
        ), [payer]);
        const displayAfter = (await simulateReturnData(displayTx, assetProgram)).toString();
        expect(Number(displayAfter)).to.equal(Number(displayBefore) * 2);
        expect((await getAccount(connection as any, fixture.ownerBaseAccount, undefined, assetProgram)).amount).to.equal(rawBalanceBefore);
        expect((await getMint(connection as any, fixture.baseMint, undefined, assetProgram)).supply).to.equal(supplyBefore);
        expect(Buffer.from(svm.getAccount(fixture.market)!.data).equals(marketBefore)).to.equal(true);
        expect((await simulateReturnData(previewTx)).equals(previewBefore)).to.equal(true);
      }
      const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
      trackV2Instruction("openLeverage", this.test?.title);

      const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount, undefined, assetProgram);
      const closeTx = await program.methods
        .closeLeverage({ closeBps: 10_000,
          debtAsset: 1,
          minAmountOut: new BN(0),
        })
        .accounts({
          market: fixture.market,
          futarchyAuthority,
          positionOwner: payer.publicKey,
          leveragePosition,
          debtMint: fixture.quoteMint,
          collateralMint: fixture.baseMint,
          debtReserveVault: fixture.quoteReserveVault,
          collateralReserveVault: fixture.baseReserveVault,
          leverageCollateralVault,
          ownerDebtAccount: fixture.ownerQuoteAccount,
          delegateFeeRecipient: null,
          delegateExecutorAccount: null,
          referralPartner: null,
          referralAccrual: null,
          leverageDelegation: null,
          delegatedProgram: null,
          authority: payer.publicKey,
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction();
      await connection.sendTransaction(closeTx, [payer]);
      trackV2Instruction("closeLeverage", this.test?.title);

      const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount, undefined, assetProgram);
      expect(ownerQuoteAfter.amount >= ownerQuoteBefore.amount).to.equal(true);
      expect(svm.getAccount(leveragePosition)).to.equal(null);
    });
  }

  it("opens and closes leverage with an immutable transfer-fee collateral mint", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 300, 1_000_000n, false, null);
    const quoteMint = await createMint(
      connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID
    );
    const fixture = await addBalancedLiquidity(232, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
      { base: baseMint, quote: quoteMint });
    const { leveragePosition, leverageCollateralVault, measurement } = await openQuoteDebtLeverage(fixture);
    const opened = cpiEvent(measurement.transaction, "leveragePositionOpened");
    const firstFee = calculateEpochFee(
      getTransferFeeConfig(await getMint(connection as any, baseMint, undefined, TOKEN_2022_PROGRAM_ID))!,
      svm.getClock().epoch,
      BigInt(opened.swap.amountOut.toString())
    );
    const storedCollateral = BigInt(opened.collateralAmount.toString());
    expect(storedCollateral).to.equal(BigInt(opened.swap.amountOut.toString()) - firstFee);
    expect((await getAccount(connection as any, leverageCollateralVault, undefined, TOKEN_2022_PROGRAM_ID)).amount)
      .to.equal(storedCollateral);

    const closeTx = await program.methods.closeLeverage({ closeBps: 10_000, debtAsset: 1, minAmountOut: new BN(0) })
      .accounts({
        market: fixture.market, futarchyAuthority, positionOwner: payer.publicKey,
        leveragePosition, debtMint: fixture.quoteMint, collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault, collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        delegateFeeRecipient: null, delegateExecutorAccount: null,
        referralPartner: null, referralAccrual: null,
        leverageDelegation: null, delegatedProgram: null, authority: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction();
    await connection.sendTransaction(closeTx, [payer]);
    const secondFee = calculateEpochFee(
      getTransferFeeConfig(await getMint(connection as any, baseMint, undefined, TOKEN_2022_PROGRAM_ID))!,
      svm.getClock().epoch,
      storedCollateral
    );
    const closed = cpiEvent(closeTx, "leveragePositionClosed");
    expect(BigInt(closed.swap.amountIn.toString())).to.equal(storedCollateral - secondFee);
    expect(svm.getAccount(leveragePosition)).to.equal(null);
  });

  // A close realizes its PnL and pays what fits in the payout lane now; the
  // rest is parked in the position until the owner withdraws it.
  async function closeQuoteDebtLeverage(fixture: any, leveragePosition: PublicKey, leverageCollateralVault: PublicKey, minAmountOut = 0n) {
    const tx = await program.methods.closeLeverage({ closeBps: 10_000, debtAsset: 1, minAmountOut: new BN(minAmountOut.toString()) })
      .accounts({
        market: fixture.market, futarchyAuthority, positionOwner: payer.publicKey,
        leveragePosition, debtMint: fixture.quoteMint, collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault, collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        delegateFeeRecipient: null, delegateExecutorAccount: null,
        referralPartner: null, referralAccrual: null,
        leverageDelegation: null, delegatedProgram: null, authority: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction();
    await connection.sendTransaction(tx, [payer]);
    return tx;
  }

  function withdrawParkedTx(fixture: any, leveragePosition: PublicKey, minDebtOut = 0n) {
    return program.methods.withdrawParkedPayout({ minDebtOut: new BN(minDebtOut.toString()) }).accounts({
      market: fixture.market, owner: payer.publicKey, leveragePosition,
      debtMint: fixture.quoteMint, debtReserveVault: fixture.quoteReserveVault,
      ownerDebtAccount: fixture.ownerQuoteAccount,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
  }

  function decodedPosition(address: PublicKey) {
    return accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(address)!.data)) as any;
  }

  function decodedMarket(address: PublicKey) {
    return accountCoder.decode("Market", Buffer.from(svm.getAccount(address)!.data)) as any;
  }

  it("parks what the payout lane cannot pay on a close and withdraws it later", async function () {
    const fixture = await addBalancedLiquidity(233, marketConfig());
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
    // 100 quote atoms of payout room left, below the close's residual: the
    // close pays that and parks the rest.
    squeezeOutflowRoom(fixture.market, 1, 100n);
    const before = (await getAccount(connection as any, fixture.ownerQuoteAccount)).amount;
    const closeTx = await closeQuoteDebtLeverage(fixture, leveragePosition, leverageCollateralVault);
    trackV2Instruction("closeLeverage", this.test?.title);
    const closed = cpiEvent(closeTx, "leveragePositionClosed");
    expect((await getAccount(connection as any, fixture.ownerQuoteAccount)).amount - before).to.equal(100n);
    expect(closed.residual.toString()).to.equal("100");
    const parked = BigInt(closed.parked.toString());
    expect(parked > 0n).to.equal(true);
    // The account stays open holding only the parked payout, which the
    // market books outside cash.
    const held = decodedPosition(leveragePosition);
    expect(BigInt(held.parked_payout.toString())).to.equal(parked);
    expect(held.collateral_amount.toString()).to.equal("0");
    expect(held.debt_shares.toString()).to.equal("0");
    expect(BigInt(decodedMarket(fixture.market).quote_side.reserves.parked_payout_liability.toString())).to.equal(parked);
    // The repaid-collateral withdrawal cannot close it while a payout is parked.
    let repaidRefused: unknown;
    try {
      await connection.sendTransaction(await program.methods.withdrawRepaidLeverage({ minCollateralOut: new BN(0) }).accounts({
        market: fixture.market, owner: payer.publicKey, leveragePosition, collateralMint: fixture.baseMint,
        collateralVault: leverageCollateralVault, ownerCollateralAccount: fixture.ownerBaseAccount,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction(), [payer]);
    } catch (error) { repaidRefused = error; }
    expect(String(repaidRefused)).to.include("InsufficientAmount");
    expect(svm.getAccount(leveragePosition)).to.not.equal(null);

    // Part of it fits first; the rest stays parked.
    squeezeOutflowRoom(fixture.market, 1, 400n);
    svm.expireBlockhash();
    const partial = await withdrawParkedTx(fixture, leveragePosition);
    await connection.sendTransactionMeasured(partial, [payer]);
    trackV2Instruction("withdrawParkedPayout", this.test?.title);
    const first = cpiEvent(partial, "parkedPayoutWithdrawn");
    const received = BigInt(first.received.toString());
    expect(received).to.equal(400n);
    expect(BigInt(first.remaining.toString())).to.equal(parked - received);
    expect(first.closed).to.equal(false);

    // With the lane empty again, the withdrawal pays the rest, empties the
    // position and closes it.
    editOutflow(fixture.market, (outflow) => {
      for (const meter of outflow.sides[1].meters) meter.level_nad = new BN(0);
    });
    svm.expireBlockhash();
    const last = await withdrawParkedTx(fixture, leveragePosition, parked - received);
    await connection.sendTransaction(last, [payer]);
    const second = cpiEvent(last, "parkedPayoutWithdrawn");
    expect(BigInt(second.received.toString())).to.equal(parked - received);
    expect(second.closed).to.equal(true);
    expect(svm.getAccount(leveragePosition)).to.equal(null);
    expect(decodedMarket(fixture.market).quote_side.reserves.parked_payout_liability.toString()).to.equal("0");
  });

  it("parks a whole close while withdrawals are paused", async function () {
    const fixture = await addBalancedLiquidity(234, marketConfig());
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
    editOutflow(fixture.market, (outflow) => { outflow.withdrawals_paused = true; });
    const before = (await getAccount(connection as any, fixture.ownerQuoteAccount)).amount;
    const closeTx = await closeQuoteDebtLeverage(fixture, leveragePosition, leverageCollateralVault);
    const closed = cpiEvent(closeTx, "leveragePositionClosed");
    // The close completes: nothing leaves, everything is parked.
    expect((await getAccount(connection as any, fixture.ownerQuoteAccount)).amount).to.equal(before);
    expect(closed.residual.toString()).to.equal("0");
    expect(BigInt(decodedPosition(leveragePosition).parked_payout.toString())).to.equal(BigInt(closed.parked.toString()));
    // The parked payout waits for the pause to end.
    svm.expireBlockhash();
    let failure: unknown;
    try { await connection.sendTransaction(await withdrawParkedTx(fixture, leveragePosition), [payer]); } catch (error) { failure = error; }
    expect(String(failure)).to.include("WithdrawalsPaused");
  });

  it("opens leverage with mutable transfer-fee collateral and uses the updated fee on close", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 300, 1_000_000n);
    const quoteMint = await createMint(
      connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID
    );
    const fixture = await addBalancedLiquidity(233, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
      { base: baseMint, quote: quoteMint });
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
    const storedCollateral = (await getAccount(connection as any, leverageCollateralVault, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    await connection.sendTransaction(new Transaction().add(
      createSetTransferFeeInstruction(baseMint, payer.publicKey, [], 600, 1_000_000n, TOKEN_2022_PROGRAM_ID)
    ), [payer]);
    const clock = svm.getClock();
    clock.epoch += 2n;
    clock.slot += 2_000n;
    clock.unixTimestamp += 2_000n;
    svm.setClock(clock);
    svm.expireBlockhash();
    const closeTx = await program.methods.closeLeverage({ closeBps: 10_000, debtAsset: 1, minAmountOut: new BN(0) })
      .accounts({
        market: fixture.market, futarchyAuthority, positionOwner: payer.publicKey,
        leveragePosition, debtMint: fixture.quoteMint, collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault, collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault,
        ownerDebtAccount: fixture.ownerQuoteAccount,
        delegateFeeRecipient: null, delegateExecutorAccount: null,
        referralPartner: null, referralAccrual: null,
        leverageDelegation: null, delegatedProgram: null, authority: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction();
    await connection.sendTransaction(closeTx, [payer]);
    const fee = calculateEpochFee(
      getTransferFeeConfig(await getMint(connection as any, baseMint, undefined, TOKEN_2022_PROGRAM_ID))!,
      clock.epoch,
      storedCollateral
    );
    expect(BigInt(cpiEvent(closeTx, "leveragePositionClosed").swap.amountIn.toString()))
      .to.equal(storedCollateral - fee);
  });

  it("liquidates leverage in the final notice epoch before a confiscatory fee activates", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 300, 1_000_000n);
    const quoteMint = await createMint(
      connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID
    );
    const fixture = await addBalancedLiquidity(237, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
      { base: baseMint, quote: quoteMint });
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);

    await connection.sendTransaction(new Transaction().add(
      createSetTransferFeeInstruction(baseMint, payer.publicKey, [], 10_000, 1_000_000n, TOKEN_2022_PROGRAM_ID)
    ), [payer]);
    const clock = svm.getClock();
    clock.epoch += 1n;
    clock.slot += 1_000n;
    clock.unixTimestamp += 1_000n;
    svm.setClock(clock);
    svm.expireBlockhash();
    const scheduled = getTransferFeeConfig(
      await getMint(connection as any, baseMint, undefined, TOKEN_2022_PROGRAM_ID)
    )!;
    expect(scheduled.newerTransferFee.epoch).to.equal(clock.epoch + 1n);

    const liquidatorDebtAccount = await createAccount(
      connection as any, payer, quoteMint, payer.publicKey, Keypair.generate(), undefined, TOKEN_2022_PROGRAM_ID
    );
    const { tx, quote: liquidated } = await executeEmergency(fixture, leveragePosition, true, leverageCollateralVault, liquidatorDebtAccount);
    expect(liquidated.swapOutput.toNumber()).to.be.greaterThan(0);
    expect(liquidated.loss.principalWrittenOff.toNumber()).to.equal(0);
    expect((accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any).debt_shares.toString()).to.equal("0");
  });

  it("socializes leverage debt when a mutable fee leaves zero liquidation credit", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 300, 1_000_000n);
    const quoteMint = await createMint(
      connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID
    );
    const fixture = await addBalancedLiquidity(235, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
      { base: baseMint, quote: quoteMint });
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
    await connection.sendTransaction(new Transaction().add(
      createSetTransferFeeInstruction(baseMint, payer.publicKey, [], 10_000, 1_000_000n, TOKEN_2022_PROGRAM_ID)
    ), [payer]);
    const clock = svm.getClock();
    clock.epoch += 2n;
    clock.slot += 2_000n;
    clock.unixTimestamp += 2_000n;
    svm.setClock(clock);
    svm.expireBlockhash();

    const liquidatorDebtAccount = await createAccount(
      connection as any, payer, quoteMint, payer.publicKey, Keypair.generate(), undefined, TOKEN_2022_PROGRAM_ID
    );
    const marketBefore = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    const seniorSupplyBefore = (await getMint(connection as any, fixture.srlpMint, undefined, TOKEN_2022_PROGRAM_ID)).supply;
    const reserveBefore = (await getAccount(connection as any, fixture.quoteReserveVault, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const { tx, quote: liquidated } = await executeEmergency(fixture, leveragePosition, true, leverageCollateralVault, liquidatorDebtAccount);
    const marketAfter = accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any;
    expect(marketBefore.tranches.junior_reserve_shares.gt(new BN(0))).to.equal(true);
    expect(marketAfter.tranches.junior_reserve_shares.isZero()).to.equal(true);
    expect(marketAfter.base_side.shares.srlp_supply.eq(marketBefore.base_side.shares.srlp_supply.sub(marketBefore.tranches.junior_reserve_shares))).to.equal(true);
    expect(marketAfter.quote_side.shares.srlp_supply.eq(marketAfter.base_side.shares.srlp_supply)).to.equal(true);
    expect((await getMint(connection as any, fixture.srlpMint, undefined, TOKEN_2022_PROGRAM_ID)).supply).to.equal(seniorSupplyBefore);
    expect((await getAccount(connection as any, fixture.quoteReserveVault, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(reserveBefore);
    expect(liquidated.swapOutput.toNumber()).to.equal(0);
    expect(liquidated.loss.principalWrittenOff.toNumber()).to.be.greaterThan(0);
    expect(cpiEvents(tx).filter((event) => event.name === "swapExecuted")).to.have.length(0);
    expect((accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any).debt_shares.toString()).to.equal("0");
  });

  it("borrows against the net collateral credited from a transfer-fee mint", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 300, 1_000_000n);
    const quoteMint = await createMint(
      connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID
    );
    const fixture = await addBalancedLiquidity(234, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
      { base: baseMint, quote: quoteMint });
    const positionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, positionId)[0];
    await connection.sendTransaction(await program.methods.depositCollateral({
      positionId, depositAmount: new BN(10_000),
    }).accounts({
      market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint,
      collateralVault: fixture.baseCollateralVault, ownerAssetAccount: fixture.ownerBaseAccount,
      borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    const position = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any;
    expect(position.base_collateral.toNumber()).to.equal(9_700);
    expect((await getAccount(connection as any, fixture.baseCollateralVault, undefined, TOKEN_2022_PROGRAM_ID)).amount)
      .to.equal(9_700n);
    await connection.sendTransaction(await program.methods.borrow({
      borrowAmount: new BN(1_000), minDebtAmountOut: new BN(1_000),
      minLiquidationCfBps: 0, referrer: null,
    }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      debtAssetMint: fixture.quoteMint, collateralAssetMint: fixture.baseMint,
      reserveVault: fixture.quoteReserveVault, ownerDebtAccount: fixture.ownerQuoteAccount,
      borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);

    await connection.sendTransaction(new Transaction().add(
      createSetTransferFeeInstruction(baseMint, payer.publicKey, [], 10_000, 1_000_000n, TOKEN_2022_PROGRAM_ID)
    ), [payer]);
    const clock = svm.getClock();
    clock.epoch += 2n;
    clock.slot += 2_000n;
    clock.unixTimestamp += 2_000n;
    svm.setClock(clock);
    svm.expireBlockhash();

    const borrowAgain = await program.methods.borrow({
      borrowAmount: new BN(1), minDebtAmountOut: new BN(1),
      minLiquidationCfBps: 0, referrer: null,
    }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      debtAssetMint: fixture.quoteMint, collateralAssetMint: fixture.baseMint,
      reserveVault: fixture.quoteReserveVault, ownerDebtAccount: fixture.ownerQuoteAccount,
      borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    let borrowError: unknown;
    try { await connection.sendTransaction(borrowAgain, [payer]); } catch (error) { borrowError = error; }
    expect(String(borrowError)).to.include("InsufficientMarketHealth");

    await connection.sendTransaction(await program.methods.repay({ repayAmount: new BN(100) }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      debtAssetMint: fixture.quoteMint, collateralAssetMint: fixture.baseMint,
      reserveVault: fixture.quoteReserveVault, 
      ownerDebtAccount: fixture.ownerQuoteAccount, borrowPosition,
      referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    // Contributions are stored in gross collateral units and discounted by
    // the mint fee whenever they underwrite debt.
    const afterRepay = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any;
    expect(afterRepay.global_health_base_contribution_for_quote_debt.toNumber()).to.be.greaterThan(0);

    const { quote } = await executeEmergency(fixture, borrowPosition, false, fixture.baseCollateralVault);
    expect(quote.swapOutput.toString()).to.equal("0");
    expect(quote.loss.principalWrittenOff.gt(new BN(0))).to.equal(true);
    expect((accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any).fixed_quote_shares.toString()).to.equal("0");
  });

  it("pays a capped-fee flash buyer the net collateral on a partial fill", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 0, 10n);
    const quoteMint = await createMint(
      connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID
    );
    const fixture = await addBalancedLiquidity(238, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
      { base: baseMint, quote: quoteMint });
    const positionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, positionId)[0];
    await connection.sendTransaction(await program.methods.depositCollateral({
      positionId, depositAmount: new BN(10_000),
    }).accounts({
      market: fixture.market, owner: payer.publicKey, assetMint: baseMint,
      collateralVault: fixture.baseCollateralVault, ownerAssetAccount: fixture.ownerBaseAccount,
      borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    await connection.sendTransaction(await program.methods.borrow({
      borrowAmount: new BN(14_500), minDebtAmountOut: new BN(14_500),
      minLiquidationCfBps: 8_500, referrer: null,
    }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      debtAssetMint: quoteMint, collateralAssetMint: baseMint,
      reserveVault: fixture.quoteReserveVault, ownerDebtAccount: fixture.ownerQuoteAccount,
      borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);

    await connection.sendTransaction(new Transaction().add(
      createSetTransferFeeInstruction(baseMint, payer.publicKey, [], 2_000, 10n, TOKEN_2022_PROGRAM_ID)
    ), [payer]);
    const clock = svm.getClock();
    clock.epoch += 2n;
    clock.slot += 2_000n;
    clock.unixTimestamp += 2_000n;
    svm.setClock(clock);
    svm.expireBlockhash();
    await swapBaseForQuote(fixture, [], 10_000, 1);
    const settleClock = svm.getClock();
    settleClock.slot += 10_000n;
    settleClock.unixTimestamp += 1_000n;
    svm.setClock(settleClock);
    svm.expireBlockhash();

    const bidderBefore = await getAccount(connection as any, fixture.ownerBaseAccount, undefined, TOKEN_2022_PROGRAM_ID);
    const { quote, event } = await executeFlash(fixture, borrowPosition, false, fixture.baseCollateralVault, 1_000);
    const bidderAfter = await getAccount(connection as any, fixture.ownerBaseAccount, undefined, TOKEN_2022_PROGRAM_ID);
    const gross = BigInt(quote.collateralDebit.toString());
    expect(gross > 50n).to.equal(true);
    expect(BigInt(quote.collateralCredit.toString())).to.equal(gross - 10n);
    expect(bidderAfter.amount - bidderBefore.amount).to.equal(gross - 10n);
    expect(event.debtRepaid.toNumber()).to.be.within(999, 1000);
  });

  for (const mode of ["legacy", "grouped", "transfer-fee", "partial", "oracle", "oracle-partial", "oracle-transfer-fee", "shared-treasury"]) {
    const groupedUi = mode === "grouped";
    const transferFee = mode.endsWith("transfer-fee");
    const partial = mode === "partial" || mode === "oracle-partial";
    const oracleMode = mode.startsWith("oracle");
    const closeBps = partial ? 5_000 : 10_000;
    it(`closes a leverage position through a delegated callback settlement (${mode})`, async function () {
      if (mode === "shared-treasury") await seedFutarchyAuthority(payer.publicKey);
      const assetProgram = transferFee || groupedUi ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
      const mints = groupedUi ? await createGroupedUiAssets() : undefined;
      const config = marketConfig();
      if (oracleMode) {
        config.amm.peakAmplificationNad = new BN(4_000_000_000);
        config.amm.coreHalfWidthBps = 1000; config.amm.fadeWidthBps = 4000;
      }
      const oracle=oracleMode ? normalizedTestOracle() : undefined;
      const fixture = await addBalancedLiquidity(65, config, oracleMode ? {
        baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1,
        baseMint: 1_000_000_000, quoteMint: 2_000_000_000,
      } : undefined, 6, assetProgram,
        mints ? { base: mints.quote, quote: mints.base } : transferFee ? {
          base: await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID),
          quote: await createTransferFeeMint(payer.publicKey, 6, 50),
        } : undefined, oracleMode ? async f => {
          return oracle!.publish(f);
        } : undefined, oracle?.policy);
      if (oracleMode) {
        await openBaseHedge(fixture, 2_000_000, undefined, oracle!.metas);
        await openQuoteHedge(fixture, 4_000_000, undefined, oracle!.metas);
      }
      const settlementAccounts = oracleMode ? hlpSwapAccounts(fixture) : [];
      const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture,
        5_000, [...settlementAccounts, ...oracle?.metas ?? []], 20_000, 1, oracleMode);
      const openedPosition = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      trackV2Instruction("openLeverage", this.test?.title);

      const leverageDelegation = deriveLeverageDelegationAddress(leveragePosition)[0];
      const createDelegationTx = await program.methods
        .createLeverageDelegation({
          debtAsset: 1,
          delegatedProgram: LEVERAGE_DELEGATE_PROGRAM_ID,
          approvedActions: LEVERAGE_DELEGATE_CLOSE,
        })
        .accounts({
          market: fixture.market,
          leveragePosition,
          leverageDelegation,
          owner: payer.publicKey,
          systemProgram: SystemProgram.programId,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .transaction();
      await connection.sendTransaction(createDelegationTx, [payer]);
      trackV2Instruction("createLeverageDelegation", this.test?.title);

      const orderId = new BN(1);
      const order = deriveLeverageOrderAddress(leveragePosition, payer.publicKey, orderId)[0];
      const executor = Keypair.generate();
      await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
      const executorTokenAccount = await createAccount(
        connection as any,
        payer,
        fixture.quoteMint,
        executor.publicKey,
        Keypair.generate(),
        undefined,
        assetProgram
      );
      const feeRecipient = await orderFeeRecipient(fixture.quoteMint, assetProgram);

      const kind = partial ? ORDER_KIND_STOP_LOSS : ORDER_KIND_TAKE_PROFIT;
      const readRisk = () =>
        (accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any).risk;
      const ema = readRisk().base_price_ema_e18 as anchor.BN;
      if (mode === "legacy") {
        const spotBefore = readRisk().cached_spot_base_price_e18 as anchor.BN;
        await swapQuoteForBase(fixture, [], 5_000, 1);
        const afterSwap = readRisk();
        expect(afterSwap.cached_spot_base_price_e18.gt(spotBefore)).to.equal(true);
        expect(afterSwap.cached_spot_base_price_e18.gt(ema.addn(1))).to.equal(true);
        expect(afterSwap.base_price_ema_e18.eq(ema)).to.equal(true);
      }
      const checksTrigger = mode === "legacy" || mode === "partial";
      const minimum = new BN("18446744073709551615");
      const checksPayoutFloor = partial;
      let exactPayout: bigint | undefined;
      const triggerPriceE18 = checksTrigger ? (partial ? ema.subn(1) : ema.addn(1)) : ema;
      const orderAccounts = { market: fixture.market, leveragePosition, order, owner: payer.publicKey };
      await connection.sendTransaction(await leverageDelegateProgram.methods
        .createLeverageOrder({
          orderId, kind, triggerPriceE18, closeBps,
          minOwnerPayout: checksPayoutFloor ? minimum : new BN(1),
        })
        .accounts({ ...orderAccounts, systemProgram: SystemProgram.programId })
        .transaction(), [payer]);

      const updateOrder = async (triggerPriceE18: anchor.BN, minOwnerPayout: anchor.BN) =>
        connection.sendTransaction(await leverageDelegateProgram.methods
          .updateLeverageOrder({ orderId, kind, triggerPriceE18, closeBps, minOwnerPayout })
          .accounts(orderAccounts).transaction(), [payer]);

      const beforeIx = await (partial
        ? leverageDelegateProgram.methods.beforeStopLoss({ orderId })
        : leverageDelegateProgram.methods.beforeTakeProfit({ orderId }))
        .accounts({
          order,
          market: fixture.market,
          leveragePosition,
          leverageDelegation,
          ownerTokenAccount: fixture.ownerQuoteAccount,
          feeRecipient,
          executorTokenAccount,
          futarchyAuthority,
          collateralMint: fixture.baseMint,
          tokenMint: fixture.quoteMint,
          executor: executor.publicKey,
        })
        .remainingAccounts(oracle?.metas ?? [])
        .instruction();
      // The Dusk-owned quote is absent outside the live close callback.
      let unauthenticated: unknown;
      try { await connection.sendTransaction(new Transaction().add(beforeIx), [payer]); }
      catch (error) { unauthenticated = error; }
      expect(String(unauthenticated)).to.include("InvalidOrder");
      expect((accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any)
        .close_approval.selected_output.toString()).to.equal("0");
      const afterIx = await leverageDelegateProgram.methods
        .afterCloseOrder({ orderId })
        .accounts({
          futarchyAuthority, feeRecipient,
          order,
          owner: payer.publicKey,
          leveragePosition,
          leverageDelegation,
          executorTokenAccount,
          ownerTokenAccount: fixture.ownerQuoteAccount,
          tokenMint: fixture.quoteMint,
          executor: executor.publicKey,
        })
        .instruction();

      const ownerQuoteBefore = await getAccount(connection as any, fixture.ownerQuoteAccount, undefined, assetProgram);
      const executorQuoteBefore = await getAccount(connection as any, executorTokenAccount, undefined, assetProgram);
      const delegatedCloseTx = await program.methods
        .delegatedCloseLeverage({
          debtAsset: 1,
          minAmountOut: new BN(0),
          closeBps,
          delegated: {
            beforeIxData: Buffer.from(beforeIx.data),
            afterIxData: Buffer.from(afterIx.data),
            beforeAccountsLen: beforeIx.keys.length,
          },
        })
        .accounts({
          market: fixture.market,
          futarchyAuthority,
          positionOwner: payer.publicKey,
          leveragePosition,
          debtMint: fixture.quoteMint,
          collateralMint: fixture.baseMint,
          debtReserveVault: fixture.quoteReserveVault,
          collateralReserveVault: fixture.baseReserveVault,
          leverageCollateralVault,
          ownerDebtAccount: fixture.ownerQuoteAccount,
          delegateFeeRecipient: feeRecipient,
          delegateExecutorAccount: executorTokenAccount,
          referralPartner: null,
          referralAccrual: null,
          leverageDelegation,
          delegatedProgram: LEVERAGE_DELEGATE_PROGRAM_ID,
          authority: executor.publicKey,
          tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID,
          eventAuthority: eventAuthority(),
          program: DUSK_PROGRAM_ID,
        })
        .remainingAccounts([...settlementAccounts, ...beforeIx.keys, ...afterIx.keys])
        .transaction();
      delegatedCloseTx.feePayer = executor.publicKey;
      const attackerAccount = await createAccount(
        connection as any,
        payer,
        fixture.quoteMint,
        Keypair.generate().publicKey,
        Keypair.generate(),
        undefined,
        assetProgram
      );
      const closeIx = delegatedCloseTx.instructions[0];
      if (checksTrigger || checksPayoutFloor || transferFee) {
        const expectRejectedClose = async (error: RegExp) => {
          const attempt = new Transaction({ feePayer: executor.publicKey });
          if (oracleMode) attempt.add(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
          attempt.add(closeIx);
          const unchanged = [fixture.market, leveragePosition, order, fixture.ownerQuoteAccount,
            fixture.baseReserveVault, fixture.quoteReserveVault, leverageCollateralVault,
            feeRecipient, executorTokenAccount].map((key) => [key, Buffer.from(svm.getAccount(key)!.data)] as const);
          await assert.rejects(connection.sendTransaction(attempt, [executor]), error);
          for (const [key, data] of unchanged) {
            assert.deepEqual(Buffer.from(svm.getAccount(key)!.data), data);
          }
          svm.expireBlockhash();
        };
        if (checksTrigger) {
          await expectRejectedClose(/TriggerNotMet/);
          if (mode === "legacy") {
            const legacyAccount = svm.getAccount(order)!;
            const coder = new anchor.BorshAccountsCoder(leverageDelegateIdl);
            const state = coder.decode("LeverageOrder", Buffer.from(legacyAccount.data));
            state.trigger_price_e18 = ema;
            state.min_owner_payout = new BN(0);
            svm.setAccount(order, {
              ...legacyAccount, data: new Uint8Array(await coder.encode("LeverageOrder", state)),
            });
            await expectRejectedClose(/InvalidOrder/);
          }
          await updateOrder(ema, checksPayoutFloor ? minimum : new BN(1));
        }
        if (checksPayoutFloor) {
          // The executor sets minAmountOut to zero. The order still requires
          // the owner's minimum net payout, including for Token-2022 assets.
          await expectRejectedClose(/MinimumPayoutNotMet/);
          await updateOrder(ema, new BN(1));
        }
        if (transferFee) {
          const preview = new Transaction({
            feePayer: executor.publicKey, recentBlockhash: svm.latestBlockhash(),
          });
          if (oracleMode) preview.add(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
          preview.add(closeIx).sign(executor);
          const simulated = svm.simulateTransaction(preview);
          if (simulated instanceof FailedTransactionMetadata) throw new Error(simulated.meta().prettyLogs());
          const [, account] = simulated.postAccounts().find(([key]) => key.equals(fixture.ownerQuoteAccount))!;
          const ownerQuote = unpackAccount(fixture.ownerQuoteAccount, {
            data: Buffer.from(account.data()), owner: new PublicKey(account.owner()),
            executable: account.executable(), lamports: Number(account.lamports()),
          }, assetProgram);
          exactPayout = ownerQuote.amount - ownerQuoteBefore.amount;
          expect(exactPayout > 0n).to.equal(true);
          await updateOrder(ema, new BN((exactPayout + 1n).toString()));
          await expectRejectedClose(/MinimumPayoutNotMet/);
          await updateOrder(ema, new BN(exactPayout.toString()));
        }
      }
      const modifiedKeys = closeIx.keys.map((meta) => ({ ...meta }));
      const payoutIndex = modifiedKeys.findIndex((meta) => meta.pubkey.equals(fixture.ownerQuoteAccount));
      expect(payoutIndex).to.be.greaterThan(-1);
      modifiedKeys[payoutIndex].pubkey = attackerAccount;
      let invalidPayout: unknown;
      try {
        await connection.sendTransaction(new Transaction().add(new TransactionInstruction({
          programId: closeIx.programId,
          data: closeIx.data,
          keys: modifiedKeys,
        })), [payer, executor]);
      } catch (error) {
        invalidPayout = error;
      }
      expect(invalidPayout).to.not.equal(undefined);
      expect(String(invalidPayout)).to.include("InvalidTokenAccount");
      expect((await getAccount(connection as any, attackerAccount, undefined, assetProgram)).amount).to.equal(0n);
      expect(svm.getAccount(leveragePosition)).to.not.equal(null);

      // The default 32 KiB heap is sufficient. Reserving 256 KiB here charges
      // compute for unused heap and can starve the oracle-partial settlement.
      if (oracleMode) delegatedCloseTx.instructions.unshift(
        ComputeBudgetProgram.setComputeUnitLimit({units: 1_400_000}));
      const measuredClose = await connection.sendTransactionMeasured(delegatedCloseTx, [executor]);
      const signature = measuredClose.signature;
      if (oracleMode) {
        console.log(`Delegated OP close ${mode}: ${measuredClose.computeUnits} CU`);
        expect(measuredClose.computeUnits < LITESVM_COMPUTE_UNIT_LIMIT).to.equal(true);
      }
      if (partial) expect((accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any)
        .close_approval.selected_output.toString()).to.equal("0");
      const delegatedSwap = await expectLeverageSwap(delegatedCloseTx,
        partial ? "leveragePositionUpdated" : "leveragePositionClosed", "leverageClose");
      expect(delegatedSwap.actor.equals(executor.publicKey)).to.equal(true);
      expect(delegatedSwap.trader.equals(payer.publicKey)).to.equal(true);
      if (mode === "legacy") {
        // This same fill would have satisfied the original live-closeout trigger.
        expect(delegatedSwap.amountOut.mul(new BN(PRICE_SCALE.toString()))
          .div(openedPosition.collateral_amount).gt(triggerPriceE18)).to.equal(true);
      }
      const meta = svm.getTransaction(Buffer.from(signature, "base64")) as any;
      const feeEvents = [...new anchor.EventParser(LEVERAGE_DELEGATE_PROGRAM_ID,
        new anchor.BorshCoder(leverageDelegateIdl)).parseLogs(meta.logs())];
      const feeEvent = feeEvents.find((event) => event.name === "OrderProtocolFeePaid")!.data as any;
      expect(feeEvent).to.not.equal(undefined);
      const value = BigInt(feeEvent.value.toString());
      const fee = BigInt(feeEvent.fee.toString());
      const feeDebit = BigInt(feeEvent.debit.toString());
      expect(fee).to.equal((value + 999n) / 1_000n);
      const treasuryBalance = (await getAccount(connection as any, feeRecipient, undefined, assetProgram)).amount;
      if (mode === "shared-treasury") {
        expect(feeRecipient.equals(fixture.ownerQuoteAccount)).to.equal(true);
        expect(treasuryBalance - ownerQuoteBefore.amount > fee).to.equal(true);
      } else {
        expect(treasuryBalance).to.equal(fee);
      }
      const expectedBounty = (BigInt(openedPosition.margin_amount.toString()) * 500n + 9_999n) / 10_000n;
      if (transferFee) {
        const feeConfig = getTransferFeeConfig(await getMint(connection as any, fixture.quoteMint, undefined, assetProgram))!;
        expect(feeDebit > fee).to.equal(true);
        expect(feeDebit - calculateEpochFee(feeConfig, svm.getClock().epoch, feeDebit)).to.equal(fee);
      }
      if (!partial) {
        expect((await getAccount(connection as any, executorTokenAccount, undefined, assetProgram)).amount - executorQuoteBefore.amount).to.equal(expectedBounty);
      }

      trackV2Instruction("delegatedCloseLeverage", this.test?.title);

      const ownerQuoteAfter = await getAccount(connection as any, fixture.ownerQuoteAccount, undefined, assetProgram);
      const executorQuoteAfter = await getAccount(connection as any, executorTokenAccount, undefined, assetProgram);

      expect((await getAccount(connection as any, feeRecipient, undefined, assetProgram)).amount > 0n).to.equal(true);
      expect(ownerQuoteAfter.amount > ownerQuoteBefore.amount).to.equal(true);
      if (exactPayout !== undefined) expect(ownerQuoteAfter.amount - ownerQuoteBefore.amount).to.equal(exactPayout);
      expect(executorQuoteAfter.amount > executorQuoteBefore.amount).to.equal(true);
      expect(svm.getAccount(leveragePosition) === null).to.equal(!partial);
      expect(svm.getAccount(order)).to.equal(null);
      if (mode === "shared-treasury") await resetFutarchyDefaults();
    });
  }

  it("parks the surplus of a decrease that repays all debt when the payout lane is short", async function () {
    const fixture = await addBalancedLiquidity(240, marketConfig());
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
    const collateral = BigInt(decodedPosition(leveragePosition).collateral_amount.toString());
    squeezeOutflowRoom(fixture.market, 1, 50n);
    const before = (await getAccount(connection as any, fixture.ownerQuoteAccount)).amount;
    const reduceTx = await program.methods.decreaseLeverage({
      debtAsset: 1, collateralAmount: new BN((collateral * 4n / 5n).toString()), minRepayOut: new BN(1),
      maxSurplusOut: new BN("18446744073709551615"), minSurplusCredit: new BN(0),
    }).accounts({
      market: fixture.market, futarchyAuthority, leveragePosition, debtMint: fixture.quoteMint, collateralMint: fixture.baseMint,
      debtReserveVault: fixture.quoteReserveVault, collateralReserveVault: fixture.baseReserveVault,
      leverageCollateralVault, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      positionOwner: payer.publicKey, owner: payer.publicKey, ownerDebtAccount: fixture.ownerQuoteAccount,
    }).transaction();
    await connection.sendTransaction(reduceTx, [payer]);
    trackV2Instruction("decreaseLeverage", this.test?.title);
    const reduced = cpiEvent(reduceTx, "leveragePositionUpdated");
    expect(reduced.debtShares.toString()).to.equal("0");
    // The lane takes 50 of the surplus now; the rest is parked in the position.
    expect((await getAccount(connection as any, fixture.ownerQuoteAccount)).amount - before).to.equal(50n);
    expect(reduced.ownerCredit.toString()).to.equal("50");
    const parked = BigInt(reduced.parked.toString());
    expect(parked > 0n).to.equal(true);
    expect(BigInt(decodedPosition(leveragePosition).parked_payout.toString())).to.equal(parked);
  });

  it("closes transfer-fee collateral while the collateral side's lane is full", async function () {
    const baseMint = await createTransferFeeMint(payer.publicKey, 6, 300, 1_000_000n, false, null);
    const quoteMint = await createMint(
      connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID
    );
    const fixture = await addBalancedLiquidity(241, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID,
      { base: baseMint, quote: quoteMint });
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture);
    // The fee withheld on the leverage-to-reserve move is not an outflow: the
    // close completes with no room left on the collateral side.
    squeezeOutflowRoom(fixture.market, 0, 0n);
    await closeQuoteDebtLeverage(fixture, leveragePosition, leverageCollateralVault);
    expect(svm.getAccount(leveragePosition)).to.equal(null);
  });

  it("completes a delegated close with no payout room by parking the whole residual", async function () {
    const fixture = await addBalancedLiquidity(239, marketConfig());
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(fixture, 5_000, [], 20_000, 1, false);
    const leverageDelegation = deriveLeverageDelegationAddress(leveragePosition)[0];
    await connection.sendTransaction(await program.methods
      .createLeverageDelegation({ debtAsset: 1, delegatedProgram: LEVERAGE_DELEGATE_PROGRAM_ID, approvedActions: LEVERAGE_DELEGATE_CLOSE })
      .accounts({ market: fixture.market, leveragePosition, leverageDelegation, owner: payer.publicKey,
        systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID })
      .transaction(), [payer]);
    const orderId = new BN(1);
    const order = deriveLeverageOrderAddress(leveragePosition, payer.publicKey, orderId)[0];
    const executor = Keypair.generate();
    await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
    const executorTokenAccount = await createAccount(connection as any, payer, fixture.quoteMint, executor.publicKey,
      Keypair.generate(), undefined, TOKEN_PROGRAM_ID);
    const feeRecipient = await orderFeeRecipient(fixture.quoteMint, TOKEN_PROGRAM_ID);
    const ema = (accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any).risk.base_price_ema_e18;
    const orderAccounts = { market: fixture.market, leveragePosition, order, owner: payer.publicKey };
    await connection.sendTransaction(await leverageDelegateProgram.methods
      .createLeverageOrder({ orderId, kind: ORDER_KIND_TAKE_PROFIT, triggerPriceE18: ema, closeBps: 10_000, minOwnerPayout: new BN(1) })
      .accounts({ ...orderAccounts, systemProgram: SystemProgram.programId }).transaction(), [payer]);
    // A stop-loss beside it, which the take-profit's fill leaves behind.
    const siblingId = new BN(2);
    const sibling = deriveLeverageOrderAddress(leveragePosition, payer.publicKey, siblingId)[0];
    await connection.sendTransaction(await leverageDelegateProgram.methods
      .createLeverageOrder({ orderId: siblingId, kind: ORDER_KIND_STOP_LOSS, triggerPriceE18: ema, closeBps: 10_000, minOwnerPayout: new BN(1) })
      .accounts({ ...orderAccounts, order: sibling, systemProgram: SystemProgram.programId }).transaction(), [payer]);
    const beforeIx = await leverageDelegateProgram.methods.beforeTakeProfit({ orderId }).accounts({
      order, market: fixture.market, leveragePosition, leverageDelegation,
      ownerTokenAccount: fixture.ownerQuoteAccount, feeRecipient, executorTokenAccount, futarchyAuthority,
      collateralMint: fixture.baseMint, tokenMint: fixture.quoteMint, executor: executor.publicKey,
    }).instruction();
    const afterIx = await leverageDelegateProgram.methods.afterCloseOrder({ orderId }).accounts({
      futarchyAuthority, feeRecipient, order, owner: payer.publicKey, leveragePosition, leverageDelegation,
      executorTokenAccount, ownerTokenAccount: fixture.ownerQuoteAccount, tokenMint: fixture.quoteMint,
      executor: executor.publicKey,
    }).instruction();
    const closeTx = await program.methods.delegatedCloseLeverage({
      debtAsset: 1, minAmountOut: new BN(0), closeBps: 10_000,
      delegated: { beforeIxData: Buffer.from(beforeIx.data), afterIxData: Buffer.from(afterIx.data), beforeAccountsLen: beforeIx.keys.length },
    }).accounts({
      market: fixture.market, futarchyAuthority, positionOwner: payer.publicKey, leveragePosition,
      debtMint: fixture.quoteMint, collateralMint: fixture.baseMint,
      debtReserveVault: fixture.quoteReserveVault, collateralReserveVault: fixture.baseReserveVault,
      leverageCollateralVault, ownerDebtAccount: fixture.ownerQuoteAccount,
      delegateFeeRecipient: feeRecipient, delegateExecutorAccount: executorTokenAccount,
      referralPartner: null, referralAccrual: null, leverageDelegation,
      delegatedProgram: LEVERAGE_DELEGATE_PROGRAM_ID, authority: executor.publicKey,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).remainingAccounts([...beforeIx.keys, ...afterIx.keys]).transaction();
    closeTx.feePayer = executor.publicKey;
    // No payout room on the debt side: fees and the owner share are parked.
    squeezeOutflowRoom(fixture.market, 1, 0n);
    const ownerBefore = (await getAccount(connection as any, fixture.ownerQuoteAccount)).amount;
    const executorBefore = (await getAccount(connection as any, executorTokenAccount)).amount;
    const feeBefore = (await getAccount(connection as any, feeRecipient)).amount;
    await connection.sendTransaction(closeTx, [executor]);
    trackV2Instruction("delegatedCloseLeverage", this.test?.title);
    const closed = cpiEvent(closeTx, "leveragePositionClosed");
    expect((await getAccount(connection as any, fixture.ownerQuoteAccount)).amount).to.equal(ownerBefore);
    expect((await getAccount(connection as any, executorTokenAccount)).amount).to.equal(executorBefore);
    expect((await getAccount(connection as any, feeRecipient)).amount).to.equal(feeBefore);
    expect(closed.residual.toString()).to.equal("0");
    const parked = BigInt(closed.parked.toString());
    expect(parked > 0n).to.equal(true);
    // The unpaid fees are the owner's: the position keeps the whole residual.
    expect(BigInt(decodedPosition(leveragePosition).parked_payout.toString())).to.equal(parked);
    expect(svm.getAccount(order)).to.equal(null);

    // Anyone may close the order left behind, once the position is gone.
    const closeSibling = async (owner = payer.publicKey, position = leveragePosition) => {
      svm.expireBlockhash();
      const tx = await leverageDelegateProgram.methods.closeOrphanedLeverageOrder()
        .accounts({ order: sibling, owner, leveragePosition: position }).transaction();
      tx.feePayer = executor.publicKey;
      return connection.sendTransaction(tx, [executor]);
    };
    const refusal = async (attempt: Promise<unknown>) => {
      try { await attempt; } catch (error) { return String(error); }
      return "accepted";
    };
    // A parked payout keeps the position open.
    expect(await refusal(closeSibling())).to.include("PositionStillOpen");
    standOutflowBalances(fixture.market);
    await connection.sendTransaction(await withdrawParkedTx(fixture, leveragePosition), [payer]);
    expect(svm.getAccount(leveragePosition)).to.equal(null);
    expect(await refusal(closeSibling(executor.publicKey))).to.include("InvalidOrder");
    expect(await refusal(closeSibling(payer.publicKey, Keypair.generate().publicKey))).to.include("InvalidOrder");
    // Lamports sent to the closed address do not hold the order open.
    await connection.requestAirdrop(leveragePosition, LAMPORTS_PER_SOL);
    const rent = BigInt(svm.getAccount(sibling)!.lamports);
    const ownerLamports = BigInt(svm.getAccount(payer.publicKey)!.lamports);
    await closeSibling();
    expect(svm.getAccount(sibling)).to.equal(null);
    expect(BigInt(svm.getAccount(payer.publicKey)!.lamports) - ownerLamports).to.equal(rent);
  });

  for (const tokenProgram of [TOKEN_PROGRAM_ID, TOKEN_2022_PROGRAM_ID]) {
    it(`charges entry-order fees on top of margin and bounty (${tokenProgram.toBase58()})`, async function () {
      const f = await addBalancedLiquidity(230, marketConfig(), undefined, 6, tokenProgram);
      const feeRecipient = await orderFeeRecipient(f.quoteMint, tokenProgram);
      const executor = Keypair.generate();
      await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
      const executorBountyAccount = await createAccount(connection as any, payer, f.quoteMint, executor.publicKey,
        Keypair.generate(), undefined, tokenProgram);
      for (const { cancel, feeDeposit, id } of [
        { cancel: true, feeDeposit: 100, id: 801 },
        { cancel: false, feeDeposit: 0, id: 802 },
        { cancel: false, feeDeposit: 100, id: 803 },
      ]) {
        const orderId = new BN(id);
        const positionId = Keypair.generate().publicKey;
        const leverageCollateralVault = deriveLeverageCollateralVaultAddress(f.market, f.baseMint)[0];
        const order = PublicKey.findProgramAddressSync([Buffer.from("leverage_entry_order"), f.market.toBuffer(),
          payer.publicKey.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
        const leveragePosition = deriveLeveragePositionAddress(f.market, payer.publicKey, positionId, order)[0];
        const fundingVault = getAssociatedTokenAddressSync(f.quoteMint, order, true, tokenProgram);
        await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(
          payer.publicKey, fundingVault, order, f.quoteMint, tokenProgram)), [payer]);
        const ownerBefore = (await getAccount(connection as any, f.ownerQuoteAccount, undefined, tokenProgram)).amount;
        const create = await leverageDelegateProgram.methods.createLeverageEntryOrder({
          orderId, positionId, debtAsset: 1, depositAmount: new BN(1_050), protocolFeeDepositAmount: new BN(feeDeposit), minOwnerRefundOut: new BN(0),
          minMarginAmount: new BN(1_000), executorBounty: new BN(50), multiplierBps: new BN(20_000),
          limitPriceE18: new BN((100n * PRICE_SCALE).toString()), minCollateralOut: new BN(1),
          expiryUnixTimestamp: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600), referrer: null,
        }).accounts({ market: f.market, debtMint: f.quoteMint, collateralMint: f.baseMint, order,
          ownerFundingAccount: f.ownerQuoteAccount, fundingVault, owner: payer.publicKey,
          tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
        }).transaction();
        if (feeDeposit === 0) {
          let failure: unknown;
          try { await connection.sendTransaction(create, [payer]); } catch (error) { failure = error; }
          expect(String(failure)).to.include("ProtocolFeeEscrowInsufficient");
          expect(svm.getAccount(order)).to.equal(null);
          continue;
        }
        await connection.sendTransaction(create, [payer]);
        const created = new anchor.BorshAccountsCoder(leverageDelegateIdl).decode("LeverageEntryOrder", Buffer.from(svm.getAccount(order)!.data)) as any;
        expect(created.margin_amount.toString()).to.equal("1000");
        expect(created.executor_bounty.toString()).to.equal("50");
        if (cancel) {
          await connection.sendTransaction(await leverageDelegateProgram.methods.cancelLeverageEntryOrder({ orderId, minOwnerRefundOut: new BN(0) }).accounts({
            order, debtMint: f.quoteMint, fundingVault, ownerFundingAccount: f.ownerQuoteAccount,
            owner: payer.publicKey, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
          }).transaction(), [payer]);
          expect((await getAccount(connection as any, f.ownerQuoteAccount, undefined, tokenProgram)).amount).to.equal(ownerBefore);
          expect((await getAccount(connection as any, feeRecipient, undefined, tokenProgram)).amount).to.equal(0n);
          continue;
        }
        const execute = async (recipient = feeRecipient, minRefund = 0) => {
          svm.expireBlockhash();
          return connection.sendTransaction(await leverageDelegateProgram.methods.executeLeverageEntryOrder({ orderId, minOwnerRefundOut: new BN(minRefund) }).accounts({
            order, market: f.market, futarchyAuthority, owner: payer.publicKey, leveragePosition,
            debtMint: f.quoteMint, collateralMint: f.baseMint, debtReserveVault: f.quoteReserveVault,
            collateralReserveVault: f.baseReserveVault, leverageCollateralVault, fundingVault,
            ownerRefundAccount: f.ownerQuoteAccount, executorBountyAccount, referralPartner: null, referralAccrual: null,
            instructionsSysvar: SYSVAR_INSTRUCTIONS_PUBKEY, executor: executor.publicKey, duskEventAuthority: eventAuthority(),
            duskProgram: DUSK_PROGRAM_ID, protocolFee: { feeRecipient: recipient }, tokenProgram: TOKEN_PROGRAM_ID,
            token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
          }).transaction(), [payer, executor]);
        };
        let rejected = false;
        try { await execute(executorBountyAccount); } catch { rejected = true; }
        expect(rejected).to.equal(true);
        expect(svm.getAccount(leveragePosition)).to.equal(null);
        expect((await getAccount(connection as any, fundingVault, undefined, tokenProgram)).amount).to.equal(BigInt(1_050 + feeDeposit));
        const bountyBefore = (await getAccount(connection as any, executorBountyAccount, undefined, tokenProgram)).amount;
        const feeBefore = (await getAccount(connection as any, feeRecipient, undefined, tokenProgram)).amount;
        await execute(feeRecipient, 98);
        const position = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
        expect(position.margin_amount.toString()).to.equal("1000");
        expect(position.debt_principal.toString()).to.equal("1000");
        expect((await getAccount(connection as any, executorBountyAccount, undefined, tokenProgram)).amount - bountyBefore).to.equal(50n);
        expect((await getAccount(connection as any, feeRecipient, undefined, tokenProgram)).amount - feeBefore).to.equal(2n);
        expect((await getAccount(connection as any, f.ownerQuoteAccount, undefined, tokenProgram)).amount).to.equal(ownerBefore - BigInt(1_050 + feeDeposit) + BigInt(98));
        expect(svm.getAccount(order)).to.equal(null);
        expect(svm.getAccount(fundingVault)).to.equal(null);
      }
    });
  }

  it("enforces a net cancellation refund and closes transfer-fee entry escrow", async function () {
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const quoteMint = await createTransferFeeMint(payer.publicKey, 6, 1_000);
    const fixture = await initializeFinalMarketWithMints(233, baseMint, quoteMint);
    const ownerQuoteAccount = await createAccount(connection as any, payer, quoteMint, payer.publicKey,
      Keypair.generate(), undefined, TOKEN_2022_PROGRAM_ID);
    await mintTo(connection as any, payer, quoteMint, ownerQuoteAccount, payer, 3_000, [], undefined, TOKEN_2022_PROGRAM_ID);
    const orderId = new BN(900);
    const order = PublicKey.findProgramAddressSync([Buffer.from("leverage_entry_order"), fixture.market.toBuffer(),
      payer.publicKey.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
    const fundingVault = getAssociatedTokenAddressSync(quoteMint, order, true, TOKEN_2022_PROGRAM_ID);
    await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(
      payer.publicKey, fundingVault, order, quoteMint, TOKEN_2022_PROGRAM_ID)), [payer]);
    await connection.sendTransaction(await leverageDelegateProgram.methods.createLeverageEntryOrder({
      orderId, positionId: Keypair.generate().publicKey, debtAsset: 1,
      depositAmount: new BN(2_000), protocolFeeDepositAmount: new BN(10), minOwnerRefundOut: new BN(0),
      minMarginAmount: new BN(1_000), executorBounty: new BN(50), multiplierBps: new BN(20_000),
      limitPriceE18: new BN((100n * PRICE_SCALE).toString()), minCollateralOut: new BN(1),
      expiryUnixTimestamp: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600), referrer: null,
    }).accounts({ market: fixture.market, debtMint: quoteMint, collateralMint: baseMint, order,
      ownerFundingAccount: ownerQuoteAccount, fundingVault, owner: payer.publicKey,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
    }).transaction(), [payer]);
    expect((await getAccount(connection as any, fundingVault, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(1_809n);
    const ownerBefore = (await getAccount(connection as any, ownerQuoteAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const cancel = async (minOwnerRefundOut: number) => connection.sendTransaction(
      await leverageDelegateProgram.methods.cancelLeverageEntryOrder({ orderId, minOwnerRefundOut: new BN(minOwnerRefundOut) })
        .accounts({ order, debtMint: quoteMint, fundingVault, ownerFundingAccount: ownerQuoteAccount,
          owner: payer.publicKey, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID })
        .transaction(), [payer]);
    let rejected = false;
    try { await cancel(1_629); } catch { rejected = true; }
    expect(rejected).to.equal(true);
    expect(svm.getAccount(order)).to.not.equal(null);
    await cancel(1_628);
    const ownerAfter = (await getAccount(connection as any, ownerQuoteAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    expect(ownerAfter - ownerBefore).to.equal(1_628n);
    expect(svm.getAccount(order)).to.equal(null);
    expect(svm.getAccount(fundingVault)).to.equal(null);
  });

  it("pays a net executor bounty from transfer-fee entry escrow", async function () {
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const quoteMint = await createTransferFeeMint(payer.publicKey, 6, 1_000);
    const fixture = await addBalancedLiquidity(234, marketConfig(), {
      baseDeposit: 100_000, quoteDeposit: 200_000, minSrlp: 1,
      baseMint: 1_000_000, quoteMint: 2_000_000,
    }, 6, TOKEN_2022_PROGRAM_ID, { base: baseMint, quote: quoteMint });
    const feeRecipient = await orderFeeRecipient(quoteMint, TOKEN_2022_PROGRAM_ID);
    const executor = Keypair.generate();
    await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
    const executorBountyAccount = await createAccount(connection as any, payer, quoteMint, executor.publicKey,
      Keypair.generate(), undefined, TOKEN_2022_PROGRAM_ID);
    const orderId = new BN(901);
    const positionId = Keypair.generate().publicKey;
    const order = PublicKey.findProgramAddressSync([Buffer.from("leverage_entry_order"), fixture.market.toBuffer(),
      payer.publicKey.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
    const leveragePosition = deriveLeveragePositionAddress(fixture.market, payer.publicKey, positionId, order)[0];
    const leverageCollateralVault = deriveLeverageCollateralVaultAddress(fixture.market, baseMint)[0];
    const fundingVault = getAssociatedTokenAddressSync(quoteMint, order, true, TOKEN_2022_PROGRAM_ID);
    await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(
      payer.publicKey, fundingVault, order, quoteMint, TOKEN_2022_PROGRAM_ID)), [payer]);
    await connection.sendTransaction(await leverageDelegateProgram.methods.createLeverageEntryOrder({
      orderId, positionId, debtAsset: 1, depositAmount: new BN(2_000), protocolFeeDepositAmount: new BN(10), minOwnerRefundOut: new BN(0),
      minMarginAmount: new BN(1_000), executorBounty: new BN(50), multiplierBps: new BN(20_000),
      limitPriceE18: new BN((100n * PRICE_SCALE).toString()), minCollateralOut: new BN(1),
      expiryUnixTimestamp: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600), referrer: null,
    }).accounts({ market: fixture.market, debtMint: quoteMint, collateralMint: baseMint, order,
      ownerFundingAccount: fixture.ownerQuoteAccount, fundingVault, owner: payer.publicKey,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
    }).transaction(), [payer]);
    await connection.sendTransaction(await leverageDelegateProgram.methods.executeLeverageEntryOrder({
      orderId, minOwnerRefundOut: new BN(0),
    }).accounts({ order, market: fixture.market, futarchyAuthority, owner: payer.publicKey, leveragePosition,
      debtMint: quoteMint, collateralMint: baseMint, debtReserveVault: fixture.quoteReserveVault,
      collateralReserveVault: fixture.baseReserveVault, leverageCollateralVault, fundingVault,
      ownerRefundAccount: fixture.ownerQuoteAccount, executorBountyAccount, referralPartner: null, referralAccrual: null,
      instructionsSysvar: SYSVAR_INSTRUCTIONS_PUBKEY, executor: executor.publicKey, duskEventAuthority: eventAuthority(),
      duskProgram: DUSK_PROGRAM_ID, protocolFee: { feeRecipient }, tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
    }).transaction(), [payer, executor]);
    expect((await getAccount(connection as any, executorBountyAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(50n);
    expect((await getAccount(connection as any, feeRecipient, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(4n);
    expect(svm.getAccount(leveragePosition)).to.not.equal(null);
    expect(svm.getAccount(order)).to.equal(null);
    expect(svm.getAccount(fundingVault)).to.equal(null);
  });

  it("takes an entry order's transfer-fee increase from margin and checks the margin Dusk records", async function () {
    const baseMint = await createMint(connection as any, payer, payer.publicKey, null, 6);
    const quoteMint = await createTransferFeeMint(payer.publicKey, 6, 100, 1_000_000n);
    const fixture = await addBalancedLiquidity(239, marketConfig(), {
      baseDeposit: 100_000, quoteDeposit: 200_000, minSrlp: 1,
      baseMint: 1_000_000, quoteMint: 2_000_000,
    }, 6, TOKEN_2022_PROGRAM_ID, { base: baseMint, quote: quoteMint });
    const feeRecipient = await orderFeeRecipient(quoteMint, TOKEN_2022_PROGRAM_ID);
    const executor = Keypair.generate();
    await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
    const executorBountyAccount = await createAccount(connection as any, payer, quoteMint, executor.publicKey,
      Keypair.generate(), undefined, TOKEN_2022_PROGRAM_ID);
    const leverageCollateralVault = deriveLeverageCollateralVaultAddress(fixture.market, baseMint)[0];
    // At the 1% creation fee a 2,000 deposit credits 1,980, and the net 50
    // bounty costs 51 gross: 1,929 of margin.
    const entryOrder = async (id: number, minMarginAmount: number, protocolFeeDepositAmount: number) => {
      const orderId = new BN(id);
      const positionId = Keypair.generate().publicKey;
      const order = PublicKey.findProgramAddressSync([Buffer.from("leverage_entry_order"), fixture.market.toBuffer(),
        payer.publicKey.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
      const leveragePosition = deriveLeveragePositionAddress(fixture.market, payer.publicKey, positionId, order)[0];
      const fundingVault = getAssociatedTokenAddressSync(quoteMint, order, true, TOKEN_2022_PROGRAM_ID);
      await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(
        payer.publicKey, fundingVault, order, quoteMint, TOKEN_2022_PROGRAM_ID)), [payer]);
      await connection.sendTransaction(await leverageDelegateProgram.methods.createLeverageEntryOrder({
        orderId, positionId, debtAsset: 1, depositAmount: new BN(2_000),
        protocolFeeDepositAmount: new BN(protocolFeeDepositAmount), minOwnerRefundOut: new BN(0), minMarginAmount: new BN(minMarginAmount),
        executorBounty: new BN(50), multiplierBps: new BN(20_000), limitPriceE18: new BN((100n * PRICE_SCALE).toString()),
        minCollateralOut: new BN(1), expiryUnixTimestamp: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600), referrer: null,
      }).accounts({ market: fixture.market, debtMint: quoteMint, collateralMint: baseMint, order,
        ownerFundingAccount: fixture.ownerQuoteAccount, fundingVault, owner: payer.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      }).transaction(), [payer]);
      const created = new anchor.BorshAccountsCoder(leverageDelegateIdl).decode("LeverageEntryOrder", Buffer.from(svm.getAccount(order)!.data)) as any;
      expect(created.deposit_credit.toString()).to.equal("1980");
      expect(created.margin_amount.toString()).to.equal("1929");
      expect(created.min_margin_amount.toString()).to.equal(minMarginAmount.toString());
      const execute = async () => {
        svm.expireBlockhash();
        return connection.sendTransaction(await leverageDelegateProgram.methods.executeLeverageEntryOrder({
          orderId, minOwnerRefundOut: new BN(0),
        }).accounts({ order, market: fixture.market, futarchyAuthority, owner: payer.publicKey, leveragePosition,
          debtMint: quoteMint, collateralMint: baseMint, debtReserveVault: fixture.quoteReserveVault,
          collateralReserveVault: fixture.baseReserveVault, leverageCollateralVault, fundingVault,
          ownerRefundAccount: fixture.ownerQuoteAccount, executorBountyAccount, referralPartner: null, referralAccrual: null,
          instructionsSysvar: SYSVAR_INSTRUCTIONS_PUBKEY, executor: executor.publicKey, duskEventAuthority: eventAuthority(),
          duskProgram: DUSK_PROGRAM_ID, protocolFee: { feeRecipient }, tokenProgram: TOKEN_PROGRAM_ID,
          token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
        }).transaction(), [payer, executor]);
      };
      const cancel = async () => connection.sendTransaction(await leverageDelegateProgram.methods
        .cancelLeverageEntryOrder({ orderId, minOwnerRefundOut: new BN(0) })
        .accounts({ order, debtMint: quoteMint, fundingVault, ownerFundingAccount: fixture.ownerQuoteAccount,
          owner: payer.publicKey, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID })
        .transaction(), [payer]);
      return { order, fundingVault, leveragePosition, execute, cancel };
    };

    // Moving 1,929 into Dusk's reserve pays a second 1% fee, so Dusk records
    // 1,909 of margin: below this owner's minimum, the order fails closed.
    const strict = await entryOrder(904, 1_929, 100);
    let failure: unknown;
    try { await strict.execute(); } catch (caught) { failure = caught; }
    expect(String(failure)).to.include("MinimumMarginNotMet");
    expect(svm.getAccount(strict.leveragePosition)).to.equal(null);
    await strict.cancel();
    expect(svm.getAccount(strict.order)).to.equal(null);

    // A scheduled increase to 10% raises the bounty's gross debit to 56, more
    // than an escrow without a fee deposit holds beyond the recorded margin.
    // The owner's margin absorbs it in both orders; a fee deposit still pays
    // the protocol fee in full.
    const minimumDeposit = await entryOrder(905, 1_000, 10);
    const withFeeDeposit = await entryOrder(906, 1_000, 100);
    await connection.sendTransaction(new Transaction().add(
      createSetTransferFeeInstruction(quoteMint, payer.publicKey, [], 1_000, 1_000_000n, TOKEN_2022_PROGRAM_ID)
    ), [payer]);
    const clock = svm.getClock();
    clock.epoch += 2n;
    clock.slot += 2_000n;
    clock.unixTimestamp += 2_000n;
    svm.setClock(clock);
    for (const entry of [minimumDeposit, withFeeDeposit]) {
      const bountyBefore = (await getAccount(connection as any, executorBountyAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
      const feeBefore = (await getAccount(connection as any, feeRecipient, undefined, TOKEN_2022_PROGRAM_ID)).amount;
      await entry.execute();
      expect((await getAccount(connection as any, executorBountyAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount - bountyBefore).to.equal(50n);
      // 1,980 - 56 = 1,924 forwarded; Dusk's 10% transfer fee leaves 1,731.
      const opened = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(entry.leveragePosition)!.data)) as any;
      expect(opened.margin_amount.toString()).to.equal("1731");
      const executionValue = BigInt(opened.margin_amount.toString()) + BigInt(opened.debt_principal.toString());
      expect((await getAccount(connection as any, feeRecipient, undefined, TOKEN_2022_PROGRAM_ID)).amount - feeBefore)
        .to.equal((executionValue + 999n) / 1_000n);
      expect(svm.getAccount(entry.order)).to.equal(null);
      expect(svm.getAccount(entry.fundingVault)).to.equal(null);
    }
  });

  for (const { kind, transferFee, donation } of [
    { kind: 1, transferFee: false, donation: 0n },
    { kind: 2, transferFee: false, donation: 0n },
    { kind: 1, transferFee: true, donation: 0n },
    { kind: 1, transferFee: false, donation: 7n },
  ]) {
    it(`charges hLP exit-order fees without reducing net keeper incentives (kind ${kind}, transfer fee ${transferFee}${donation ? ", pre-funded custody" : ""})`, async function () {
      const assetProgram = transferFee ? TOKEN_2022_PROGRAM_ID : TOKEN_PROGRAM_ID;
      const f = transferFee
        ? await addBalancedLiquidity(231, marketConfig(), {
            baseDeposit: 100_000, quoteDeposit: 200_000, minSrlp: 1,
            baseMint: 1_000_000, quoteMint: 2_000_000,
          }, 6, assetProgram, {
            base: await createTransferFeeMint(payer.publicKey, 6, 1_000),
            quote: await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, assetProgram),
          })
        : await addBalancedLiquidity(231);
      // This fixture opens a vault at exactly the day's hLP funding limit; lift it.
      rewriteMarket(f.market, (market) => { market.hlp_funding_limit.max_daily_bps = 65_535; });
      const hedge = await openBaseHedge(f, 20_000);
      await initializeLpTransferHook(f, f.baseHlpMint);
      const orderId = new BN(900 + kind);
      const order = PublicKey.findProgramAddressSync([Buffer.from("hlp_order"), f.market.toBuffer(), payer.publicKey.toBuffer(),
        f.baseHlpMint.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
      const custodyHlpAccount = await createToken2022Ata(f.baseHlpMint, order);
      const yieldAccounts = await initializeYieldAccounts(f, order, f.baseHlpMint, "hlp");
      const custodyTargetAccount = await createAccount(connection as any, payer, f.baseMint, order, Keypair.generate(), undefined, assetProgram);
      // Anyone can transfer into the order's custody before a keeper uses it.
      if (donation > 0n) await mintTo(connection as any, payer, f.baseMint, custodyTargetAccount, payer, donation, [], undefined, assetProgram);
      const executor = Keypair.generate();
      await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
      const executorTargetAccount = await createAccount(connection as any, payer, f.baseMint, executor.publicKey, Keypair.generate(), undefined, assetProgram);
      const feeRecipient = await orderFeeRecipient(f.baseMint, assetProgram);
      await connection.sendTransaction(await leverageDelegateProgram.methods.createHlpOrder({
        orderId, kind, hlpAmount: new BN(1_000), triggerNad: new BN(kind === 1 ? 100_000_000_000 : 1), minTargetAmountOut: new BN(1),
      }).accounts({ market: f.market, targetHlpMint: f.baseHlpMint, baseMint: f.baseMint, quoteMint: f.quoteMint, order,
        ownerHlpAccount: hedge.ownerBaseHlpAccount, custodyHlpAccount, ...yieldAccounts, owner: payer.publicKey,
        duskEventAuthority: eventAuthority(), duskProgram: DUSK_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      }).remainingAccounts(buildLpTransferHookAccountMetas({ lpMint: f.baseHlpMint, market: f.market, sourceOwner: payer.publicKey,
        destinationOwner: order, baseMint: f.baseMint, quoteMint: f.quoteMint, tokenKind: "hlp" })).transaction(), [payer]);
      const ownerBefore = (await getAccount(connection as any, f.ownerBaseAccount, undefined, assetProgram)).amount;
      // The executor passes both vaults' srLP accounts first, so the trigger
      // and the exit read the settled vault; without them the order refuses.
      const execute = async (recipient = feeRecipient, settle = true) => {
        svm.expireBlockhash();
        return connection.sendTransaction(await leverageDelegateProgram.methods.executeHlpOrder({ orderId }).accounts({
          order, market: f.market, futarchyAuthority, baseMint: f.baseMint, quoteMint: f.quoteMint,
          srlpMint: f.srlpMint, targetHlpMint: f.baseHlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
          custodyTargetAccount, custodyHlpAccount, hlpSrlpAccount: hedge.hlpSrlpAccount,
          ...yieldAccounts, ownerTargetAccount: f.ownerBaseAccount, executorTargetAccount, executor: executor.publicKey,
          orderOwner: payer.publicKey, duskEventAuthority: eventAuthority(), duskProgram: DUSK_PROGRAM_ID,
          protocolFee: { feeRecipient: recipient }, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        }).remainingAccounts(settle ? hlpSwapAccounts(f) : []).transaction(), [payer, executor]);
      };
      await rejectsWith(() => execute(feeRecipient, false), "HlpSettlementAccountsRequired");
      let rejected = false;
      try { await execute(executorTargetAccount); } catch { rejected = true; }
      expect(rejected).to.equal(true);
      expect((await getAccount(connection as any, custodyHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(1_000n);
      expect((await getAccount(connection as any, feeRecipient, undefined, assetProgram)).amount).to.equal(0n);
      const signature = await execute();
      const meta = svm.getTransaction(Buffer.from(signature, "base64")) as any;
      const feeEvent = [...new anchor.EventParser(LEVERAGE_DELEGATE_PROGRAM_ID,
        new anchor.BorshCoder(leverageDelegateIdl)).parseLogs(meta.logs())]
        .find((event) => event.name === "OrderProtocolFeePaid")!.data as any;
      const ownerCredit = (await getAccount(connection as any, f.ownerBaseAccount, undefined, assetProgram)).amount - ownerBefore;
      const keeperCredit = (await getAccount(connection as any, executorTargetAccount, undefined, assetProgram)).amount;
      const protocolCredit = (await getAccount(connection as any, feeRecipient, undefined, assetProgram)).amount;
      // Fees and the incentive use the withdrawal alone; an earlier custody
      // balance reaches the owner when the account closes.
      const output = BigInt(feeEvent.value.toString());
      expect(protocolCredit).to.equal((output + 999n) / 1_000n);
      expect(keeperCredit).to.equal((output * 500n + 9_999n) / 10_000n);
      expect(ownerCredit > 0n).to.equal(true);
      if (!transferFee) expect(ownerCredit).to.equal(output - keeperCredit - protocolCredit + donation);
      expect(svm.getAccount(custodyTargetAccount)).to.equal(null);
      rejected = false;
      try { await execute(); } catch { rejected = true; }
      expect(rejected).to.equal(true);
      expect((await getAccount(connection as any, feeRecipient, undefined, assetProgram)).amount).to.equal(protocolCredit);
    });
  }

  for (const referenceValue of [1_000_000n, 985_000n]) {
    it(`settles a health-only ramp-discount flash at reference value ${referenceValue}`, async function () {
      const f = await addBalancedLiquidity(271, marketConfig(), {
        baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1,
        baseMint: 500_000_000, quoteMint: 500_000_000,
      });
      const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f, 945_000);
      const seedReference = () => {
        const p = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
        const account = svm.getAccount(f.market)!;
        const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
        const collateral = BigInt(p.collateral_amount.toString());
        const price = (referenceValue * PRICE_SCALE + collateral - 1n) / collateral;
        market.risk.base_price_ema_e18 = new BN(price.toString());
        market.risk.quote_price_ema_e18 = new BN((PRICE_SCALE * PRICE_SCALE / price).toString());
        market.risk.last_snapshot_slot = new BN(svm.getClock().slot.toString());
        market.last_update_slot = new BN(svm.getClock().slot.toString());
        market.risk_revision = market.curve_revision;
        const body = Buffer.alloc(account.data.length - 8);
        const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
        svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
          (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length)])) });
        svm.expireBlockhash();
      };
      seedReference();
      const accounts = { market: f.market, borrowPosition: null, leveragePosition,
        collateralMint: f.baseMint, debtMint: f.quoteMint };
      const preview = async (maxRepayment = new BN(100_000), full = false) => program.coder.types.decode("flashLiquidationQuote", await simulateReturnData(
        await program.methods.previewFlashLiquidation({ debtAsset: 1, maxRepayment, full }).accounts(accounts).transaction())) as any;
      if (referenceValue === 985_000n) {
        // 4.06% equity: a partial at the ramp discount would lower health, so
        // the close factor opens the full close instead.
        let refused = "";
        try { await preview(); } catch (error) { refused = String(error); }
        expect(refused, refused).to.contain("LiquidationDoesNotImproveHealth");
        const full = await preview(new BN(0), true);
        expect(full.full).to.equal(true);
        const { event } = await executeFlash(f, leveragePosition, true, leverageCollateralVault, 0, true);
        expect(event.remainingDebt.toString()).to.equal("0");
        return;
      }
      // A request above the close factor is clamped to half the debt shares.
      const position = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      const largest = await preview(new BN("18446744073709551615"));
      expect(largest.debtSharesToBurn.toString()).to.equal(position.debt_shares.divn(2).toString());
      expect(largest.healthAfter.debt.mul(largest.healthBefore.collateralValue)
        .lt(largest.healthBefore.debt.mul(largest.healthAfter.collateralValue))).to.equal(true);
      let fullRefused = "";
      try { await preview(new BN(0), true); } catch (error) { fullRefused = String(error); }
      expect(fullRefused, fullRefused).to.contain("LiquidationRepayTooLarge");
      const marketBefore = Buffer.from(svm.getAccount(f.market)!.data);
      const positionBefore = Buffer.from(svm.getAccount(leveragePosition)!.data);
      const early = await preview();
      const clock = svm.getClock(); clock.unixTimestamp += 120n;
      svm.setClock(clock); svm.expireBlockhash();
      const late = await preview();
      expect(late.rates.buyerDiscountBps).to.equal(early.rates.buyerDiscountBps);
      expect(late.payment.toString()).to.equal(early.payment.toString());
      expect(late.collateralDebit.toString()).to.equal(early.collateralDebit.toString());
      expect(Buffer.from(svm.getAccount(f.market)!.data).equals(marketBefore)).to.equal(true);
      expect(Buffer.from(svm.getAccount(leveragePosition)!.data).equals(positionBefore)).to.equal(true);
      const { quote, event } = await executeFlash(f, leveragePosition, true, leverageCollateralVault, 100_000);
      expect(quote.rates.buyerDiscountBps).to.be.within(50, 499);
      expect(quote.repayment.toNumber()).to.be.within(99_999, 100_000);
      expect(quote.repayment.sub(event.debtRepaid).toNumber()).to.be.within(0, 1);
      expect(quote.healthAfter.debt.mul(quote.healthBefore.collateralValue)
        .lt(quote.healthBefore.debt.mul(quote.healthAfter.collateralValue))).to.equal(true);
      expect(event.loss.principalWrittenOff.toString()).to.equal("0");
    });
  }

  it("flash liquidation binds the pair, rolls back underpayment, and settles only the isolated payment", async function () {
    const f = await addBalancedLiquidity(241);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f);
    const other = await openQuoteDebtLeverage(f);
    await swapBaseForQuote(f, [], 80_000, 1);
    const clock = svm.getClock();
    clock.slot += 600n;
    clock.unixTimestamp += 300n;
    svm.setClock(clock);
    svm.expireBlockhash();
    const readAccounts = { market: f.market, borrowPosition: null, leveragePosition,
      collateralMint: f.baseMint, debtMint: f.quoteMint };
    const healthTx = await program.methods.previewLiquidationHealth(1).accounts(readAccounts).transaction();
    const health = program.coder.types.decode("liquidationHealth", await simulateReturnData(healthTx)) as any;
    expect(health.debt.gt(new BN(0))).to.equal(true);
    trackV2Instruction("previewLiquidationHealth", this.test?.title);
    const quote = program.coder.types.decode("flashLiquidationQuote", await simulateReturnData(
      await program.methods.previewFlashLiquidation({ debtAsset: 1, maxRepayment: new BN(0), full: true })
        .accounts(readAccounts).transaction())) as any;
    trackV2Instruction("previewFlashLiquidation", this.test?.title);
    const session = PublicKey.findProgramAddressSync([Buffer.from("liquidation-session"), leveragePosition.toBuffer()], DUSK_PROGRAM_ID)[0];
    const repaymentVault = PublicKey.findProgramAddressSync([Buffer.from("liquidation-payment"), leveragePosition.toBuffer(), f.quoteMint.toBuffer()], DUSK_PROGRAM_ID)[0];
    const accounts = { ...readAccounts, buyer: payer.publicKey, collateralVault: leverageCollateralVault,
      reserveVault: f.quoteReserveVault, 
      buyerCollateralAccount: f.ownerBaseAccount, buyerRefundAccount: f.ownerQuoteAccount, ownerDebtAccount: f.ownerQuoteAccount,
      futarchyAuthority, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, debtTokenProgram: TOKEN_PROGRAM_ID };
    const common = { accounts, session, repaymentVault, instructions: SYSVAR_INSTRUCTIONS_PUBKEY,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID };
    const begin = await program.methods.beginFlashLiquidation({ position: leveragePosition, debtAsset: 1,
      maxRepayment: new BN(0), maxPayment: quote.payment, minCollateralCredit: quote.collateralCredit,
      minBuyerCredit: new BN(0), full: true, settleIndex: 3 }).accounts({ ...common, systemProgram: SystemProgram.programId }).instruction();
    const settle = await program.methods.settleFlashLiquidation().accounts({ ...common, collateralReserveVault: null }).instruction();
    const prefix = ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 });
    const payment = (amount: bigint) => createTransferCheckedInstruction(f.ownerQuoteAccount, f.quoteMint,
      repaymentVault, payer.publicKey, amount, 6);
    const repayInstruction = (position: PublicKey) => program.methods.repayLeverage({ debtAsset: 1, amount: new BN(1) }).accounts({
      market: f.market, futarchyAuthority, positionOwner: payer.publicKey, leveragePosition: position,
      debtMint: f.quoteMint, collateralMint: f.baseMint, debtReserveVault: f.quoteReserveVault,
      ownerDebtAccount: f.ownerQuoteAccount,
      referralPartner: null, referralAccrual: null, owner: payer.publicKey,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).instruction();
    const snapshot = () => [f.market, leveragePosition, leverageCollateralVault, f.ownerBaseAccount,
      f.quoteReserveVault].map(key => Buffer.from(svm.getAccount(key)!.data).toString("hex"));
    const before = snapshot();
    let rejected = false;
    try { await connection.sendTransaction(new Transaction().add(prefix, begin), [payer]); } catch { rejected = true; }
    expect(rejected).to.equal(true);
    expect(snapshot()).to.deep.equal(before);
    expect(svm.getAccount(session)).to.equal(null);
    svm.expireBlockhash();
    rejected = false;
    try { await connection.sendTransaction(new Transaction().add(prefix, begin,
      payment(BigInt(quote.payment.toString()) - 1n), settle), [payer]); } catch { rejected = true; }
    expect(rejected).to.equal(true);
    expect(snapshot()).to.deep.equal(before);
    expect(svm.getAccount(session)).to.equal(null);
    svm.expireBlockhash();
    let lockedError: unknown;
    try { await connection.sendTransaction(new Transaction().add(prefix, begin,
      await repayInstruction(leveragePosition), settle), [payer]); } catch (error) { lockedError = error; }
    expect(String(lockedError)).to.include("LiquidationSessionActive");
    expect(snapshot()).to.deep.equal(before);
    svm.expireBlockhash();
    const paired = await program.methods.beginFlashLiquidation({ position: leveragePosition, debtAsset: 1,
      maxRepayment: new BN(0), maxPayment: quote.payment, minCollateralCredit: quote.collateralCredit,
      minBuyerCredit: new BN(0), full: true, settleIndex: 5 }).accounts({ ...common, systemProgram: SystemProgram.programId }).instruction();
    const withdraw = await program.methods.removeLiquidity({ srlpAmount: new BN(1_000),
      minBaseAmountOut: new BN(0), minQuoteAmountOut: new BN(0) }).accounts({
      market: f.market, owner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint,
      srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
      ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
      baseYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).instruction();
    const lpBefore = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const otherBefore = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(other.leveragePosition)!.data)) as any;
    const tx = new Transaction().add(prefix, paired, withdraw, await repayInstruction(other.leveragePosition),
      payment(BigInt(quote.payment.toString()) + 123n), settle);
    await connection.sendTransaction(tx, [payer]);
    expect((await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(lpBefore - 1_000n);
    trackV2Instruction("beginFlashLiquidation", this.test?.title);
    trackV2Instruction("settleFlashLiquidation", this.test?.title);
    const otherAfter = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(other.leveragePosition)!.data)) as any;
    expect(otherAfter.debt_shares.lt(otherBefore.debt_shares)).to.equal(true);
    expect(svm.getAccount(session)).to.equal(null);
    expectRepaymentVaultClosed(repaymentVault, tx);
    const position = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(position.debt_shares.toString()).to.equal("0");
    expect(position.collateral_amount.toString()).to.equal("0");
    expect(position.active_liquidation_session.equals(PublicKey.default)).to.equal(true);
    const event = cpiEvent(tx, "flashLiquidationSettled");
    expect(event.loss.interestCanceled.gte(new BN(0))).to.equal(true);
  });

  it("flash liquidation can repay through Dusk without withdrawing and returning principal cash", async function () {
    const f = await addBalancedLiquidity(243);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f);
    await swapBaseForQuote(f, [], 80_000, 1);
    const clock = svm.getClock(); clock.slot += 2_000n; clock.unixTimestamp += 1_000n;
    svm.setClock(clock); svm.expireBlockhash();
    const readAccounts = { market: f.market, borrowPosition: null, leveragePosition, collateralMint: f.baseMint, debtMint: f.quoteMint };
    const ammQuote = program.coder.types.decode("flashAmmLiquidationQuote", await simulateReturnData(
      await program.methods.previewFlashAmmLiquidation({ debtAsset: 1, maxRepayment: new BN(0), full: true })
        .accounts({ preview: readAccounts, futarchyAuthority }).transaction())) as any;
    trackV2Instruction("previewFlashAmmLiquidation", this.test?.title);
    const quote = ammQuote.liquidation;
    const session = PublicKey.findProgramAddressSync([Buffer.from("liquidation-session"), leveragePosition.toBuffer()], DUSK_PROGRAM_ID)[0];
    const repaymentVault = PublicKey.findProgramAddressSync([Buffer.from("liquidation-payment"), leveragePosition.toBuffer(), f.quoteMint.toBuffer()], DUSK_PROGRAM_ID)[0];
    const accounts = { ...readAccounts, buyer: payer.publicKey, collateralVault: leverageCollateralVault,
      reserveVault: f.quoteReserveVault, 
      buyerCollateralAccount: f.ownerBaseAccount, buyerRefundAccount: f.ownerQuoteAccount, ownerDebtAccount: f.ownerQuoteAccount,
      futarchyAuthority, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, debtTokenProgram: TOKEN_PROGRAM_ID };
    const common = { accounts, session, repaymentVault, instructions: SYSVAR_INSTRUCTIONS_PUBKEY,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID };
    const protectedPositionBefore = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    const protectedBegin = await program.methods.beginFlashLiquidation({ position: leveragePosition, debtAsset: 1,
      maxRepayment: new BN(0), maxPayment: quote.payment, minCollateralCredit: quote.collateralCredit,
      minBuyerCredit: ammQuote.buyerCredit.add(new BN(1)), full: true, settleIndex: 2 })
      .accounts({ ...common, systemProgram: SystemProgram.programId }).instruction();
    const protectedSettle = await program.methods.settleFlashLiquidation().accounts({ ...common, collateralReserveVault: f.baseReserveVault }).instruction();
    let protectedRejected = false;
    try {
      await connection.sendTransaction(new Transaction().add(
        ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }), protectedBegin, protectedSettle), [payer]);
    } catch { protectedRejected = true; }
    expect(protectedRejected, "a final payout below the buyer's bound must roll back the liquidation").to.equal(true);
    expect(svm.getAccount(session)).to.equal(null);
    const protectedPositionAfter = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(protectedPositionAfter.debt_shares.toString()).to.equal(protectedPositionBefore.debt_shares.toString());
    expect(protectedPositionAfter.collateral_amount.toString()).to.equal(protectedPositionBefore.collateral_amount.toString());
    const begin = await program.methods.beginFlashLiquidation({ position: leveragePosition, debtAsset: 1,
      maxRepayment: new BN(0), maxPayment: quote.payment, minCollateralCredit: quote.collateralCredit,
      minBuyerCredit: ammQuote.buyerCredit, full: true, settleIndex: 2 })
      .accounts({ ...common, systemProgram: SystemProgram.programId }).instruction();
    const settle = await program.methods.settleFlashLiquidation().accounts({ ...common, collateralReserveVault: f.baseReserveVault }).instruction();
    const before = (await getAccount(connection as any, f.ownerQuoteAccount)).amount;
    const collateralBefore = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
    const tx = new Transaction().add(ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }), begin, settle);
    await connection.sendTransaction(tx, [payer]);
    const after = (await getAccount(connection as any, f.ownerQuoteAccount)).amount;
    expect(after > before).to.equal(true);
    expect(BigInt(ammQuote.buyerCredit.toString()) > 0n).to.equal(true);
    expect((await getAccount(connection as any, f.ownerBaseAccount)).amount).to.equal(collateralBefore);
    expectRepaymentVaultClosed(repaymentVault, tx);
    expect(svm.getAccount(session)).to.equal(null);
    expect(cpiEvents(tx).filter(event => event.name === "swapExecuted")).to.have.length(1);
    expect(cpiEvent(tx, "flashLiquidationSettled").remainingDebt.toString()).to.equal("0");
  });

  it("emergency AMM liquidation pays the progressive reward and writes off only uncovered principal", async function () {
    const f = await addBalancedLiquidity(242);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f);
    await swapBaseForQuote(f, [], 80_000, 1);
    const clock = svm.getClock();
    clock.slot += 600n; clock.unixTimestamp += 300n;
    svm.setClock(clock); svm.expireBlockhash();
    const p = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    const readAccounts = { market: f.market, borrowPosition: null, leveragePosition, collateralMint: f.baseMint, debtMint: f.quoteMint };
    const previewTx = await program.methods.previewEmergencyLiquidation({ debtAsset: 1, collateralDebit: p.collateral_amount, full: true })
      .accounts({ preview: readAccounts, futarchyAuthority }).transaction();
    previewTx.instructions.unshift(ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }));
    const quote = program.coder.types.decode("emergencyLiquidationQuote", await simulateReturnData(previewTx)) as any;
    trackV2Instruction("previewEmergencyLiquidation", this.test?.title);
    expect(quote.rates.emergencyRewardBps).to.equal(100);
    expect(quote.fee.toString()).to.equal("0");
    const callerAccount = await createAccount(connection as any, payer, f.quoteMint, payer.publicKey, Keypair.generate());
    const accounts = { ...readAccounts, buyer: payer.publicKey, collateralVault: leverageCollateralVault,
      reserveVault: f.quoteReserveVault, 
      buyerCollateralAccount: f.ownerBaseAccount, buyerRefundAccount: callerAccount, ownerDebtAccount: f.ownerQuoteAccount,
      futarchyAuthority, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, debtTokenProgram: TOKEN_PROGRAM_ID };
    const tx = await program.methods.emergencyLiquidation({ debtAsset: 1, collateralDebit: p.collateral_amount, full: true,
      minRewardCredit: quote.rewardCredit, minSwapOutput: quote.swapOutput })
      .accounts({ accounts, collateralReserveVault: f.baseReserveVault, instructions: SYSVAR_INSTRUCTIONS_PUBKEY,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).transaction();
    tx.instructions.unshift(ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }));
    await connection.sendTransaction(tx, [payer]);
    trackV2Instruction("emergencyLiquidation", this.test?.title);
    const event = cpiEvent(tx, "emergencyLiquidationSettled");
    expect(event.quote.loss.principalWrittenOff.gt(new BN(0))).to.equal(true);
    expect((await getAccount(connection as any, callerAccount)).amount).to.equal(BigInt(quote.rewardCredit.toString()));
    const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(after.debt_shares.toString()).to.equal("0");
    expect(after.collateral_amount.toString()).to.equal("0");
    expect(cpiEvents(tx).filter(event => event.name === "swapExecuted")).to.have.length(1);
  });

  it("pays a liquidated owner through any debt-token account the owner holds", async function () {
    const f = await addBalancedLiquidity(251);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f);
    await swapBaseForQuote(f, [], 80_000, 1);
    const clock = svm.getClock();
    clock.slot += 600n; clock.unixTimestamp += 300n;
    svm.setClock(clock); svm.expireBlockhash();
    const p = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    // Another account the owner holds, not its associated token account.
    const other = await createAccount(connection as any, payer, f.quoteMint, payer.publicKey, Keypair.generate());
    const accounts = { ...(await liquidationAccounts(f, leveragePosition, true, leverageCollateralVault)),
      ownerDebtAccount: other };
    const tx = await program.methods.emergencyLiquidation({ debtAsset: 1, collateralDebit: p.collateral_amount, full: true,
      minRewardCredit: new BN(0), minSwapOutput: new BN(0) }).accounts({ accounts,
        collateralReserveVault: f.baseReserveVault, instructions: SYSVAR_INSTRUCTIONS_PUBKEY,
        eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).remainingAccounts(hlpSwapAccounts(f)).transaction();
    tx.instructions.unshift(ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }),
      ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
    // An owner who reassigns its associated token account cannot block the
    // liquidation: any account it holds settles it.
    await connection.sendTransactionMeasured(tx, [payer]);
    expect(cpiEvent(tx, "emergencyLiquidationSettled").quote.full).to.equal(true);
  });

  it("bounds concentrated emergency write-offs within one transaction", async function () {
    for (const feeBps of [25, 300]) { for (const withHlp of [false, true]) {
      const config = marketConfig();
      config.swapFeeBps = feeBps;
      config.divergenceFeeShareCapBps = 0; config.volatilityFeeShareCapBps = 0;
      config.amm.peakAmplificationNad = new BN(3_000_000_000);
      config.amm.coreHalfWidthBps = 250; config.amm.fadeWidthBps = 500;
      const f = await addBalancedLiquidity(302, config, {baseDeposit:1_000_000_000,quoteDeposit:2_000_000_000,
        minSrlp:1,baseMint:5_000_000_000,quoteMint:5_000_000_000});
      if (withHlp) {await openBaseHedge(f,100_000_000);await openQuoteHedge(f,200_000_000);}
      const {leveragePosition,leverageCollateralVault} = await openQuoteDebtLeverage(f,1_000_000,
        withHlp?hlpSwapAccounts(f):[]);
      const account = svm.getAccount(f.market)!;
      const market = accountCoder.decode("Market",Buffer.from(account.data)) as any;
      const positionAccount = svm.getAccount(leveragePosition)!;
      const position = accountCoder.decode("LeveragePosition",Buffer.from(positionAccount.data)) as any;
      const debt = BigInt(position.debt_shares.toString()) * BigInt(market.debt.quote_borrow_index_nad.toString()) / 1_000_000_000n;
      const value = debt * 999n / 1_000n; // Insolvent at the EMA price: emergency settlement opens.
      const price = value * PRICE_SCALE / BigInt(position.collateral_amount.toString());
      market.risk.base_price_ema_e18 = new BN(price.toString());
      market.risk.quote_price_ema_e18 = new BN((PRICE_SCALE * PRICE_SCALE / price).toString());
      market.risk.last_snapshot_slot = new BN(svm.getClock().slot.toString());
      market.last_update_slot = new BN(svm.getClock().slot.toString());market.risk_revision=market.curve_revision;
      const body = Buffer.alloc(account.data.length-8);
      const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market,body);
      svm.setAccount(f.market,{...account,data:new Uint8Array(Buffer.concat([(accountCoder as any).accountDiscriminator("Market"),body.subarray(0,length)]))});
      svm.setAccount(leveragePosition,{...positionAccount,data:new Uint8Array(await accountCoder.encode("LeveragePosition",position))});
      svm.expireBlockhash();
      const preview=await program.methods.previewEmergencyLiquidation({debtAsset:1,collateralDebit:position.collateral_amount,full:true})
        .accounts({preview:{market:f.market,borrowPosition:null,leveragePosition,collateralMint:f.baseMint,debtMint:f.quoteMint},futarchyAuthority}).transaction();
      preview.instructions.unshift(ComputeBudgetProgram.requestHeapFrame({bytes:256*1024}),ComputeBudgetProgram.setComputeUnitLimit({units:1_400_000}));
      const quote=program.coder.types.decode("emergencyLiquidationQuote",await simulateReturnData(preview)) as any;
      expect(quote.full).to.equal(true);
      expect(quote.healthBefore.collateralValue.lte(quote.healthBefore.debt)).to.equal(true);
      const executed=await executeEmergency(f,leveragePosition,true,leverageCollateralVault);
      expect(executed.computeUnits<1_400_000n).to.equal(true);
      expect(executed.quote.swapOutput.eq(quote.swapOutput)).to.equal(true);
      const after=accountCoder.decode("LeveragePosition",Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      expect(after.debt_shares.isZero()&&after.collateral_amount.isZero()).to.equal(true);
      console.info(`concentrated emergency write-off: fee=${feeBps}, hLP=${withHlp}, CU=${executed.computeUnits}`);
    }}
  });

  it("concentrated flash fees reach junior without changing hLP income and emergency write-offs price at the EMA reference", async function () {
    const config = marketConfig();
    config.amm.peakAmplificationNad = new BN(4_000_000_000);
    config.amm.coreHalfWidthBps = 100; config.amm.fadeWidthBps = 400;
    const f = await addBalancedLiquidity(245, config, { baseDeposit: 1_000_000_000, quoteDeposit: 2_000_000_000,
      minSrlp: 1, baseMint: 5_000_000_000, quoteMint: 5_000_000_000 });
    await openBaseHedge(f, 100_000_000);
    await openQuoteHedge(f, 200_000_000);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f, 1_000_000, hlpSwapAccounts(f));
    const seedValue = async (value: bigint) => {
      const p = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      const account = svm.getAccount(f.market)!;
      const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
      const price = (value * PRICE_SCALE + BigInt(p.collateral_amount.toString()) - 1n) / BigInt(p.collateral_amount.toString());
      market.risk.base_price_ema_e18 = new BN(price.toString());
      market.risk.quote_price_ema_e18 = new BN((PRICE_SCALE * PRICE_SCALE / price).toString());
      market.risk.last_snapshot_slot = new BN(svm.getClock().slot.toString());
      market.last_update_slot = new BN(svm.getClock().slot.toString()); market.risk_revision = market.curve_revision;
      const body = Buffer.alloc(account.data.length - 8);
      const layout = (accountCoder as any).accountLayouts.get("Market");
      const length = layout.layout.encode(market, body);
      svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length)])) });
      svm.expireBlockhash();
      return market;
    };
    const before = await seedValue(1_064_000n);
    const { event } = await executeFlash(f, leveragePosition, true, leverageCollateralVault, 100_000);
    expect(event.fee.gt(new BN(0))).to.equal(true);
    const after = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    for (const vault of ["base_hlp_vault", "quote_hlp_vault"]) {
      expect(after[vault].quote_interest_growth_index_q64.eq(before[vault].quote_interest_growth_index_q64)).to.equal(true);
    }
    await seedValue(890_000n); // insolvent at the EMA price on the remaining ~900k debt
    const sdk = new DuskLiquidations(createDuskProgram({ provider: program.provider as any }), payer.publicKey);
    const live = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    const request = { market: f.market, position: leveragePosition, kind: "leverage" as const,
      debtAsset: "quote" as const, collateralDebit: BigInt(live.collateral_amount.toString()), full: true };
    const beforeSpotMove = await sdk.previewEmergency(request);
    await swapBaseForQuote(f, hlpSwapAccounts(f), 100_000_000, 1);
    const afterSpotMove = await sdk.previewEmergency(request);
    expect(afterSpotMove.referencePriceE18.eq(beforeSpotMove.referencePriceE18)).to.equal(true);
    // The reference depth is the depth EMA capped at the live
    // depth, so a spot swap moves it only as far as it moves the live depth,
    // never past the EMA. A swap keeps its fee in the pool, which raises the
    // live depth; rebuilding the curve can round it down by about one part in
    // a billion (here 5,656,854,255,787,593 -> 5,656,854,252,445,694), which
    // moves the settlement by less than an atom. Neither is a lever on it.
    const emaDepth = new BN((accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any)
      .risk.curve_depth_ema_nad.toString());
    const depths = `${beforeSpotMove.referenceDepthNad} -> ${afterSpotMove.referenceDepthNad} (EMA ${emaDepth}); `
      + `output ${beforeSpotMove.swapOutput} -> ${afterSpotMove.swapOutput}`;
    const ppm = (value: InstanceType<typeof BN>) => value.sub(value.divn(1_000_000));
    expect(afterSpotMove.referenceDepthNad.gte(ppm(beforeSpotMove.referenceDepthNad)), depths).to.equal(true);
    expect(afterSpotMove.referenceDepthNad.lte(emaDepth), depths).to.equal(true);
    expect(afterSpotMove.swapOutput.gte(ppm(beforeSpotMove.swapOutput).subn(1)), depths).to.equal(true);
    expect(afterSpotMove.healthBefore.collateralValue.eq(beforeSpotMove.healthBefore.collateralValue)).to.equal(true);
    const plan = await sdk.buildEmergency({ ...request, caller: payer.publicKey });
    const transaction = new Transaction().add(...plan.instructions);
    await connection.sendTransaction(transaction, [payer]);
    const quote = cpiEvent(transaction, "emergencyLiquidationSettled").quote;
    expect(quote.swapOutput.eq(plan.quote.swapOutput)).to.equal(true);
    expect(BigInt(quote.referencePriceE18.toString())).to.equal(plan.reference.priceE18);
    expect(BigInt(quote.referenceDepthNad.toString())).to.equal(plan.reference.depthNad);
    expect(quote.full).to.equal(true);
    expect(quote.healthBefore.collateralValue.lte(quote.healthBefore.debt)).to.equal(true);
    const remaining = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(remaining.debt_shares.isZero() && remaining.collateral_amount.isZero()).to.equal(true);
  });

  it("flash settlement clears a base-debt short position after an adverse price rise", async function () {
    const f = await addBalancedLiquidity(247);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f, 1_000, [], 20_000, 0);
    await swapQuoteForBase(f, [], 160_000, 1);
    const clock = svm.getClock(); clock.slot += 2_000n; clock.unixTimestamp += 1_000n;
    svm.setClock(clock); svm.expireBlockhash();
    const { event } = await executeFlash(f, leveragePosition, true, leverageCollateralVault, 0, true, 0n, 0);
    expect(event.debtAsset).to.equal(0);
    expect(event.remainingDebt.toString()).to.equal("0");
    expect(event.loss.principalWrittenOff.gt(new BN(0))).to.equal(true);
    const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(after.debt_principal.toString()).to.equal("0");
    expect(after.collateral_amount.toString()).to.equal("0");
  });

  it("flash debt transfer fees use net credits and prior donations cannot satisfy a new payment but are refunded", async function () {
    const base = await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID);
    const quoteMint = await createTransferFeeMint(payer.publicKey, 6, 50, 1_000n);
    const f = await addBalancedLiquidity(246, marketConfig(), {
      baseDeposit: 1_000_000_000, quoteDeposit: 2_000_000_000, minSrlp: 1,
      baseMint: 5_000_000_000, quoteMint: 5_000_000_000,
    }, 6, TOKEN_2022_PROGRAM_ID, { base, quote: quoteMint });
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f, 1_000_000);
    const p = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    const account = svm.getAccount(f.market)!;
    const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
    const price = (1_063_000n * PRICE_SCALE + BigInt(p.collateral_amount.toString()) - 1n) / BigInt(p.collateral_amount.toString());
    market.risk.base_price_ema_e18 = new BN(price.toString());
    market.risk.quote_price_ema_e18 = new BN((PRICE_SCALE * PRICE_SCALE / price).toString());
    market.risk.last_snapshot_slot = new BN(svm.getClock().slot.toString());
    market.last_update_slot = new BN(svm.getClock().slot.toString()); market.risk_revision = market.curve_revision;
    const body = Buffer.alloc(account.data.length - 8);
    const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
    svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length)])) });
    svm.expireBlockhash();
    const reserveBefore = (await getAccount(connection as any, f.quoteReserveVault, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const first = await executeFlash(f, leveragePosition, true, leverageCollateralVault, 10_000);
    expect(first.quote.payment.gt(first.quote.repayment.add(first.quote.fee))).to.equal(true);
    // The repayment and the liquidation fee both land in the reserve vault at
    // their net credit.
    expect((await getAccount(connection as any, f.quoteReserveVault, undefined, TOKEN_2022_PROGRAM_ID)).amount - reserveBefore)
      .to.equal(BigInt(first.event.debtRepaid.toString()) + BigInt(first.event.fee.toString()));
    const repaymentVault = PublicKey.findProgramAddressSync([Buffer.from("liquidation-payment"), leveragePosition.toBuffer(), f.quoteMint.toBuffer()], DUSK_PROGRAM_ID)[0];
    await connection.sendTransaction(new Transaction().add(createTransferCheckedInstruction(
      f.ownerQuoteAccount, f.quoteMint, repaymentVault, payer.publicKey, 123n, 6, [], TOKEN_2022_PROGRAM_ID)), [payer]);
    const donated = (await getAccount(connection as any, repaymentVault, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const positionBefore = Buffer.from(svm.getAccount(leveragePosition)!.data);
    let rejected: unknown;
    try { await executeFlash(f, leveragePosition, true, leverageCollateralVault, 10_000, false, -1n); }
    catch (error) { rejected = error; }
    expect(String(rejected)).to.include("InsufficientAmount");
    expect(Buffer.from(svm.getAccount(leveragePosition)!.data).equals(positionBefore)).to.equal(true);
    svm.expireBlockhash();
    expect(donated > 0n).to.equal(true);
    await executeFlash(f, leveragePosition, true, leverageCollateralVault, 10_000);
    // Settlement returns the whole vault to the buyer, including the donation
    // that could not count as payment.
    await expectWithheldFeeVault(repaymentVault);
    const session = PublicKey.findProgramAddressSync([Buffer.from("liquidation-session"), leveragePosition.toBuffer()], DUSK_PROGRAM_ID)[0];
    expect(svm.getAccount(session)).to.equal(null);
  });

  it("emergency write-off waits for EMA insolvency while flash handles the solvent band", async function () {
    const f = await addBalancedLiquidity(244);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f);
    await swapBaseForQuote(f, [], 80_000, 1);
    const p = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    const setEmaValue = async (value: bigint, depthDivisor = 1n) => {
      const account = svm.getAccount(f.market)!;
      const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
      const price = (value * PRICE_SCALE + BigInt(p.collateral_amount.toString()) - 1n) / BigInt(p.collateral_amount.toString());
      market.risk.base_price_ema_e18 = new BN(price.toString());
      market.risk.quote_price_ema_e18 = new BN((PRICE_SCALE * PRICE_SCALE / price).toString());
      market.risk.curve_depth_ema_nad = new BN((BigInt(market.risk.curve_depth_ema_nad.toString()) / depthDivisor).toString());
      market.risk.last_snapshot_slot = new BN(svm.getClock().slot.toString());
      market.last_update_slot = new BN(svm.getClock().slot.toString());
      market.risk_revision = market.curve_revision;
      const layout = (accountCoder as any).accountLayouts.get("Market");
      const body = Buffer.alloc(account.data.length - 8);
      const len = layout.layout.encode(market, body);
      svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
        (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, len)])) });
      svm.expireBlockhash();
    };
    const sdk = new DuskLiquidations(createDuskProgram({ provider: program.provider as any }), payer.publicKey);
    const request = { market: f.market, position: leveragePosition, kind: "leverage" as const,
      debtAsset: "quote" as const, collateralDebit: p.collateral_amount, full: true };
    // 5.66% equity is liquidatable through flash; emergency waits for insolvency.
    await setEmaValue(1_060n);
    let rejected: unknown;
    try { await executeEmergency(f, leveragePosition, true, leverageCollateralVault); } catch (error) { rejected = error; }
    expect(String(rejected)).to.include("PositionNotLiquidatable");
    // At 4.76% equity a flash partial at the ramp discount would lower health,
    // so the flash path may close in full. Emergency settlement stays closed
    // to a solvent position, partial or whole.
    await setEmaValue(1_050n);
    let flashPartialError = "";
    try { await sdk.preview({ ...request, maxRepayment: 200n, full: false }); } catch (error) { flashPartialError = String(error); }
    expect(flashPartialError, flashPartialError).to.contain("LiquidationDoesNotImproveHealth");
    expect((await sdk.preview({ ...request, maxRepayment: 0n, full: true })).full).to.equal(true);
    let solventFullError: any;
    try { await sdk.previewEmergency(request); } catch (error) { solventFullError = error; }
    expect(solventFullError?.simulation?.value?.logs?.join("\n")).to.include("PositionNotLiquidatable");
    let solventPartialError: any;
    try { await sdk.previewEmergency({ ...request, collateralDebit: 100n, full: false }); }
    catch (error) { solventPartialError = error; }
    expect(solventPartialError?.simulation?.value?.logs?.join("\n")).to.include("PositionNotLiquidatable");
    // Insolvent at the EMA price, on a shallow depth EMA: the write-off opens
    // and clears the position whole.
    await setEmaValue(990n, 100n);
    const plan = await sdk.buildEmergency({ ...request, caller: payer.publicKey });
    const transaction = new Transaction().add(...plan.instructions);
    const { computeUnits } = await connection.sendTransactionMeasured(transaction, [payer]);
    const quote = cpiEvent(transaction, "emergencyLiquidationSettled").quote;
    expect(quote.swapOutput.eq(plan.quote.swapOutput)).to.equal(true);
    expect(quote.rewardCredit.eq(plan.quote.rewardCredit)).to.equal(true);
    expect(quote.loss.principalWrittenOff.eq(plan.quote.loss.principalWrittenOff)).to.equal(true);
    const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(after.debt_shares.toString()).to.equal("0");
    expect(after.collateral_amount.toString()).to.equal("0");
    console.log(`    Insolvent emergency write-off: ${computeUnits.toLocaleString()} CU`);
    // Keep headroom for PDA/address-dependent account-validation work.
    expect(computeUnits <= 1_250_000n).to.equal(true);
    expect(quote.healthBefore.collateralValue.lte(quote.healthBefore.debt)).to.equal(true);
    expect(quote.loss.principalWrittenOff.gt(new BN(0))).to.equal(true);
  });

  // An oracle-market leverage position with both hLP vaults and a day of
  // interest, just insolvent at the EMA price: emergency settlement opens. The
  // fresh report sits at that EMA price.
  async function oracleEmergencyRequest(seed: number, tiered = false, scale = 1) {
    if (tiered) await updateInterestRevenue(10_000, 5_000);
    const config = marketConfig();
    config.swapFeeBps = 300;
    config.divergenceFeeShareCapBps = 0; config.volatilityFeeShareCapBps = 0;
    config.amm.peakAmplificationNad = new BN(3_000_000_000);
    config.amm.coreHalfWidthBps = 250; config.amm.fadeWidthBps = 500;
    const oracle = normalizedTestOracle(2_500);
    const f = await addBalancedLiquidity(seed, config, { baseDeposit: 1_000_000_000 * scale, quoteDeposit: 2_000_000_000 * scale,
      minSrlp: 1, baseMint: 5_000_000_000 * scale, quoteMint: 5_000_000_000 * scale }, 6, TOKEN_PROGRAM_ID, undefined,
      async fixture => oracle.publish(fixture), oracle.policy);
    await openBaseHedge(f, 100_000_000 * scale, undefined, oracle.metas);
    await openQuoteHedge(f, 200_000_000 * scale, undefined, oracle.metas);
    const referral = tiered ? {
      partner: await configureReferralPartner(payer.publicKey, 5_000),
      accrual: await initializeReferralAccrual(payer.publicKey, f.market, f.quoteMint),
    } : undefined;
    const { leveragePosition } = await openQuoteDebtLeverage(f, 1_000_000 * scale,
      [...hlpSwapAccounts(f), ...oracle.metas], 20_000, 1, true, referral);
    const now = svm.getClock();
    now.slot += 216_000n; now.unixTimestamp += 86_400n; svm.setClock(now);
    const account = svm.getAccount(f.market)!;
    const market = accountCoder.decode("Market", Buffer.from(account.data)) as any;
    const positionAccount = svm.getAccount(leveragePosition)!;
    const p = accountCoder.decode("LeveragePosition", Buffer.from(positionAccount.data)) as any;
    const collateral = BigInt(p.collateral_amount.toString());
    if (tiered) {
      // Ten percent of reference collateral spans two maintenance bands.
      p.margin_terms.reference_collateral = new BN((collateral * 10n).toString());
      svm.setAccount(leveragePosition, {
        ...positionAccount,
        data: new Uint8Array(await accountCoder.encode("LeveragePosition", p)),
      });
    }
    const debt = BigInt(p.debt_shares.toString()) * BigInt(market.debt.quote_borrow_index_nad.toString()) / 1_000_000_000n;
    const price = debt * 999n / 1_000n * PRICE_SCALE / collateral;
    market.risk.base_price_ema_e18 = new BN(price.toString());
    market.risk.quote_price_ema_e18 = new BN((PRICE_SCALE * PRICE_SCALE / price).toString());
    market.risk.last_snapshot_slot = new BN(now.slot.toString());
    market.last_update_slot = new BN(now.slot.toString()); market.risk_revision = market.curve_revision;
    const body = Buffer.alloc(account.data.length - 8);
    const length = (accountCoder as any).accountLayouts.get("Market").layout.encode(market, body);
    svm.setAccount(f.market, { ...account, data: new Uint8Array(Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, length)])) });
    const feed = svm.getAccount(oracle.key)!;
    const report = Buffer.from(feed.data);
    report.writeBigUInt64LE(price, 104); report.writeBigInt64LE(now.unixTimestamp, 120);
    report.writeBigUInt64LE(now.slot, 128); report.writeBigUInt64LE(report.readBigUInt64LE(136) + 1n, 136);
    svm.setAccount(oracle.key, { ...feed, data: report });
    svm.expireBlockhash();
    const request = { market: f.market, position: leveragePosition, kind: "leverage" as const,
      debtAsset: "quote" as const, collateralDebit: collateral, full: true };
    return { oracle, leveragePosition, collateral, request, referral };
  }

  it("emergency AMM liquidation executes on oracle markets against the native EMA reference", async function () {
    const sdk = new DuskLiquidations(createDuskProgram({ provider: program.provider as any }), payer.publicKey);
    // The second market is a hundred thousand times deeper: bad debt must
    // stay liquidatable where curve products pass 128 bits.
    for (const [seed, scale] of [[256, 1], [260, 100_000]]) {
      const { oracle, leveragePosition, request } = await oracleEmergencyRequest(seed, false, scale);
      const preview = await sdk.previewEmergency(request);
      trackV2Instruction("previewEmergencyLiquidation", this.test?.title);
      const plan = await sdk.buildEmergency({ ...request, caller: payer.publicKey });
      const transaction = new Transaction().add(...plan.instructions);
      expect(transaction.instructions.some(ix => ix.keys.some(meta => meta.pubkey.equals(oracle.key)))).to.equal(true);
      const { computeUnits } = await connection.sendTransactionMeasured(transaction, [payer]);
      trackV2Instruction("emergencyLiquidation", this.test?.title);
      const quote = cpiEvent(transaction, "emergencyLiquidationSettled").quote;
      expect(quote.swapOutput.eq(preview.swapOutput)).to.equal(true);
      expect(quote.healthBefore.collateralValue.lte(quote.healthBefore.debt)).to.equal(true);
      const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      expect(after.debt_shares.toString()).to.equal("0");
      expect(after.collateral_amount.toString()).to.equal("0");
      console.log(`    Oracle-market emergency write-off${scale === 1 ? "" : " (deep)"}: ${computeUnits.toLocaleString()} CU`);
      // Keep headroom for PDA/address-dependent account-validation work.
      expect(computeUnits <= 1_250_000n).to.equal(true);
    }
  });

  it("settles a full tiered oracle liquidation on the default heap", async function () {
    const sdk = new DuskLiquidations(createDuskProgram({ provider: program.provider as any }), payer.publicKey);
    const { leveragePosition, request, referral } = await oracleEmergencyRequest(259, true);
    const preview = await sdk.previewEmergency(request);
    const plan = await sdk.buildEmergency({ ...request, caller: payer.publicKey });
    const instructions = plan.instructions.filter(ix =>
      !(ix.programId.equals(ComputeBudgetProgram.programId) && ix.data[0] === 1));
    expect(instructions.some(ix => ix.keys.some(meta => meta.pubkey.equals(referral!.accrual)))).to.equal(true);
    const transaction = new Transaction().add(...instructions);
    const { computeUnits } = await connection.sendTransactionMeasured(transaction, [payer]);
    trackV2Instruction("emergencyLiquidation", this.test?.title);
    const quote = cpiEvent(transaction, "emergencyLiquidationSettled").quote;
    // Insolvent at the EMA price. A 950 bps maintenance rate confirms both
    // the 700 and 1,200 bps bands contributed.
    expect(quote.healthBefore.collateralValue.lte(quote.healthBefore.debt)).to.equal(true);
    expect(Number(quote.healthBefore.maintenanceBps)).to.equal(950);
    expect(quote.swapOutput.eq(preview.swapOutput)).to.equal(true);
    expect(quote.repayment.eq(preview.repayment)).to.equal(true);
    const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(after.debt_shares.toString()).to.equal("0");
    expect(after.collateral_amount.toString()).to.equal("0");
    console.log("    Tiered oracle full emergency liquidation: " + computeUnits.toLocaleString() + " CU on the default heap");
    expect(computeUnits <= 1_400_000n).to.equal(true);
  });

  it("emergency AMM liquidation beyond the default 32 KiB heap runs on its requested heap frame", async function () {
    const sdk = new DuskLiquidations(createDuskProgram({ provider: program.provider as any }), payer.publicKey);
    const { oracle, leveragePosition, request } = await oracleEmergencyRequest(258);
    const preview = await sdk.previewEmergency(request);
    const plan = await sdk.buildEmergency({ ...request, caller: payer.publicKey });
    // Every account entry costs the entrypoint 48 heap bytes. Another 200
    // read-only entries take this liquidation past the default 32 KiB frame.
    const liquidation = plan.instructions[plan.instructions.length - 1];
    const padded = new TransactionInstruction({ programId: liquidation.programId, data: liquidation.data,
      keys: [...liquidation.keys, ...Array.from({ length: 200 }, () => ({ pubkey: oracle.key, isSigner: false, isWritable: false }))] });
    const heapFrame = (ix: TransactionInstruction) => ix.programId.equals(ComputeBudgetProgram.programId) && ix.data[0] === 1;
    const prefix = plan.instructions.slice(0, -1);
    expect(prefix.some(heapFrame)).to.equal(true);
    const before = Buffer.from(svm.getAccount(leveragePosition)!.data);
    let rejected: unknown;
    try { await connection.sendTransaction(new Transaction().add(...prefix.filter(ix => !heapFrame(ix)), padded), [payer]); }
    catch (error) { rejected = error; }
    // Without the frame the entrypoint runs out of heap. The runtime words the
    // fault by version, so assert the fault, not one wording.
    const failure = String(rejected);
    expect(rejected, "the instruction must fail without its heap frame").to.not.equal(undefined);
    expect(failure, failure).to.match(/Access violation|memory allocation failed|out of memory/);
    expect(Buffer.from(svm.getAccount(leveragePosition)!.data).equals(before)).to.equal(true);
    svm.expireBlockhash();
    const transaction = new Transaction().add(...prefix, padded);
    await connection.sendTransaction(transaction, [payer]);
    trackV2Instruction("emergencyLiquidation", this.test?.title);
    expect(cpiEvent(transaction, "emergencyLiquidationSettled").quote.swapOutput.eq(preview.swapOutput)).to.equal(true);
    const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(after.debt_shares.toString()).to.equal("0");
  });

  const operatorAtSlot = (value: {toString(): string}) => {
    const clock = svm.getClock(), next = BigInt(value.toString());
    if (next > clock.slot) clock.unixTimestamp += (next - clock.slot) / 5n;
    clock.slot = next; svm.setClock(clock); svm.expireBlockhash();
  };
  async function operatorFixture(seed: number, mints?: {base: PublicKey; quote: PublicKey}) {
    const f = mints
      ? await addBalancedLiquidity(seed, marketConfig(), undefined, 6, TOKEN_2022_PROGRAM_ID, mints)
      : await addBalancedLiquidity(seed);
    const sdkProgram = createDuskProgram({provider: program.provider});
    const operator = new DuskOperator(sdkProgram);
    const owner = payer.publicKey;
    const metadata = {version: 1, title: "Market settings", descriptionUri: "ipfs://operator-settings", descriptionSha256: Array(32).fill(3), descriptionLen: 1};
    const send = async (build: {transaction: Transaction}, signers: Keypair[] = []) => {
      build.transaction.feePayer = owner; svm.expireBlockhash();
      build.transaction.recentBlockhash = (await connection.getLatestBlockhash()).blockhash;
      return connection.sendTransaction(build.transaction, [payer, ...signers]);
    };
    const fee = (baseFeeBps: number) => feeParameterUpdate({baseFeeBps, divergenceFeeShareCapBps: 0, volatilityFeeShareCapBps: 0,
      divergenceFeeCoefficientNad: 0, volatilityFeeCoefficientNad: 0, volatilityHalfLifeMs: 60_000,
      volatilityShockCapNad: 0, volatilityAccumulatorCapNad: 0});
    return {f, sdkProgram, operator, owner, metadata, send, fee};
  }

  if (process.env.DUSK_EXPECT_SHORT_NOTICE === "1") {
    for (const seed of [251, 252]) {
      it(`uses short devnet notices for jrLP and operator changes (market seed ${seed})`, async function () {
        const {f, sdkProgram, operator, owner, metadata, send, fee} = await operatorFixture(seed);
        const tranches = new DuskTranches(sdkProgram);
        const short = await operator.market(f.market);
        expect(short.juniorExitConfig.minimumNoticeSlots.toString()).to.equal("2500");
        expect(short.juniorExitConfig.maximumNoticeSlots.toString()).to.equal("2500");
        expect(short.juniorExitConfig.exerciseWindowSlots.toString()).to.equal("864000");
        await send(await tranches.initialize({market: f.market, payer: owner }));
        await send(await tranches.convert({market: f.market, owner,
          action: {kind: "enter", seniorAmount: 20_000, minimumJunior: 20_000}}));
        if (seed === 252) {
          // An existing market can still mirror the earlier 7–10 day schedule until
          // its first exit request under the short-notice build.
          const account = svm.getAccount(f.market)!;
          const data = Buffer.from(account.data);
          const market = accountCoder.decode("Market", data);
          market.junior_exit_config.minimum_notice_slots = new BN(3_024_000);
          market.junior_exit_config.maximum_notice_slots = new BN(4_320_000);
          (accountCoder as any).accountLayouts.get("Market").layout.encode(market, data, 8);
          svm.setAccount(f.market, {...account, data});
        }

        const slot = svm.getClock().slot;
        const request = await tranches.convert({market: f.market, owner,
          action: {kind: "requestExit", juniorAmount: 10_000}});
        await send(request);
        const updated = await operator.market(f.market);
        expect(updated.juniorExitConfig.minimumNoticeSlots.toString()).to.equal("2500");
        expect(updated.juniorExitConfig.maximumNoticeSlots.toString()).to.equal("2500");
        const announcement = await operator.announce({market: f.market, payer: owner, operator: owner,
          metadata, updates: [fee(50)]});
        await send(announcement);
        const exit = await sdkProgram.account.juniorExitAccount.fetch(request.exit);
        const proposal = await operator.proposal(announcement.proposal);
        expect(BigInt(exit.ticket.readyAt.toString()) - slot).to.equal(2500n);
        expect(proposal.executeAfterSlot.sub(proposal.announcedAtSlot).toString()).to.equal("3750");
        expect(proposal.deadlineSlot.sub(proposal.executeAfterSlot).toString()).to.equal("3024000");
        const expectedSenior = exit.ticket.receipts.mul(updated.tranches.juniorReserveShares)
          .div(updated.tranches.juniorReceiptSupply);
        const convert = async () => send(await tranches.convert({market: f.market, owner,
          action: {kind: "convertExit", minimumSenior: expectedSenior}}));
        const execute = async () => send(await operator.execute({market: f.market, proposal: announcement.proposal}));

        operatorAtSlot(exit.ticket.readyAt.subn(1));
        let error: unknown;
        try { await convert(); } catch (e) { error = e; }
        expect(String(error)).to.include("InvalidArgument");
        operatorAtSlot(exit.ticket.readyAt);
        await convert();
        const converted = await operator.market(f.market);
        expect(converted.tranches.queuedReceipts.toString()).to.equal("0");
        expect(updated.tranches.juniorReserveShares.sub(converted.tranches.juniorReserveShares).toString())
          .to.equal(expectedSenior.toString());
        operatorAtSlot(proposal.executeAfterSlot.subn(1));
        error = undefined;
        try { await execute(); } catch (e) { error = e; }
        expect(String(error)).to.include("OperatorNoticeNotReady");
        operatorAtSlot(proposal.executeAfterSlot);
        await execute();
        expect((await operator.market(f.market)).config.swapFeeBps).to.equal(50);
      });
    }
  }

  it("announces exactly one replaceable operator bundle without locking LP ownership", async function () {
    const {f, sdkProgram, operator, owner, metadata, send, fee} = await operatorFixture(251);
    standOutflowBalances(f.market, 1n);
    const initial = await operator.market(f.market);
    expect(initial.hlpFundingLimit.maxDailyBps).to.equal(3_000);
    expect(Object.values(initial.hlpFundingLimit.risk).every(x => x === 0)).to.equal(true);
    expect(initial.operator.authority.equals(owner)).to.equal(true);
    const balance = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const first = await operator.announce({market: f.market, payer: owner, operator: owner, metadata, updates: [fee(50)]});
    await send(first); trackV2Instruction("announceOperatorChange", this.test?.title);
    const sealed = await operator.proposal(first.proposal);
    expect(await operator.verifyDigest(sealed)).to.equal(true);
    const noticeSlots = process.env.DUSK_EXPECT_SHORT_NOTICE === "1" ? "3750" : "4752000";
    expect(sealed.executeAfterSlot.sub(sealed.announcedAtSlot).toString()).to.equal(noticeSlots);
    expect((await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(balance);
    operatorAtSlot(sealed.announcedAtSlot.addn(100));
    const second = await operator.announce({market: f.market, payer: owner, operator: owner, metadata,
      updates: [fee(75), dailyHlpFundingLimitParameterUpdate(1_900)]});
    await send(second);
    const replacement = await operator.proposal(second.proposal);
    expect(replacement.executeAfterSlot.sub(sealed.executeAfterSlot).toString()).to.equal("100");
    expect((await operator.pending(f.market))!.address.equals(second.proposal)).to.equal(true);
    operatorAtSlot(sealed.executeAfterSlot);
    let error: unknown;
    try { await send(await operator.execute({market: f.market, proposal: first.proposal})); } catch (e) {error=e;}
    expect(String(error)).to.include("OperatorProposalStale");
    error=undefined;
    try { await send(await operator.execute({market: f.market, proposal: second.proposal})); } catch (e) {error=e;}
    expect(String(error)).to.include("OperatorNoticeNotReady");
    expect((await operator.market(f.market)).config.swapFeeBps).to.equal(initial.config.swapFeeBps);
    await send(await operator.resolve({market: f.market, proposal: first.proposal}));
    trackV2Instruction("resolveOperatorChange", this.test?.title);
    expect(svm.getAccount(first.proposal)?.data.length ?? 0).to.equal(0);
    operatorAtSlot(replacement.executeAfterSlot);
    await send(await operator.execute({market: f.market, proposal: second.proposal}));
    trackV2Instruction("executeOperatorChange", this.test?.title);
    const applied = await operator.market(f.market);
    expect(applied.config.swapFeeBps).to.equal(75);
    expect(applied.hlpFundingLimit.maxDailyBps).to.equal(1_900);
    expect(await operator.pending(f.market)).to.equal(null);
    await send(await operator.resolve({market: f.market, proposal: second.proposal}));
    // A legacy 10% ceiling stays in force until explicitly cleared. The
    // operator cannot raise it, even after the complete notice period.
    const ceiling = async (outflowCapBps: number) => send({ transaction: await program.methods
      .configureOutflowBreaker({ guardians: [FIRST_GUARDIAN], outflowCapBps })
      .accounts({authoritySigner: owner, futarchyAuthority}).transaction() });
    const preview = async () => {
      const data = await simulateReturnData(await program.methods.previewOutflow()
        .accounts({market: f.market, futarchyAuthority}).transaction());
      const value = program.coder.types.decode("previewOutflow", data) as any;
      return [value.base_cash ?? value.baseCash, value.base_borrow ?? value.baseBorrow]
        .map((v: { toString(): string }) => Number(v.toString()));
    };
    await ceiling(1_000);
    const normal = await preview();
    const policy = riskLimitsParameterUpdate({ maxHlpFundingBps: 1_250, overrides: {
      outflowCapBps: 2_000, outflowRefillHours: 16, floorRiseHours: 72, floorFallHours: 1,
      warmupHours: 6, laneShareBps: 5_000, hlpRefillHours: 6,
    }});
    const risk = await operator.announce({ market: f.market, payer: owner, operator: owner, metadata, updates: [policy] });
    await send(risk);
    const notice = await operator.proposal(risk.proposal);
    expect(notice.executeAfterSlot.sub(notice.announcedAtSlot).toString()).to.equal(noticeSlots);
    operatorAtSlot(notice.executeAfterSlot.subn(1));
    error = undefined;
    try { await send(await operator.execute({market: f.market, proposal: risk.proposal})); } catch (e) { error = e; }
    expect(String(error)).to.include("OperatorNoticeNotReady");
    expect(await preview()).to.deep.equal(normal);
    operatorAtSlot(notice.executeAfterSlot);
    await send(await operator.execute({market: f.market, proposal: risk.proposal}));
    const active = await operator.market(f.market);
    expect(active.hlpFundingLimit.maxDailyBps).to.equal(1_250);
    expect(active.hlpFundingLimit.risk).to.deep.equal(policy.overrides);
    expect(normal[0]).to.be.greaterThan(0);
    expect(await preview()).to.deep.equal([normal[0], Math.floor(normal[0]! / 2)]);
    await ceiling(0);
    expect(await preview()).to.deep.equal([normal[0]! * 2, normal[0]]);
    error = undefined;
    try {
      await send(await operator.announce({market:f.market, payer:owner, operator:owner, metadata,
        updates:[dailyHlpFundingLimitParameterUpdate(1_251)]}));
    } catch (e) { error = e; }
    expect(String(error)).to.include("InvalidParameterUpdate");
    await send(await operator.resolve({market: f.market, proposal: risk.proposal}));
    const cancelled = await operator.announce({market: f.market, payer: owner, operator: owner, metadata, updates: [fee(80)]});
    await send(cancelled);
    await send(await operator.cancel({market: f.market, proposal: cancelled.proposal, operator: owner}));
    const expiring = await operator.announce({market: f.market, payer: owner, operator: owner, metadata, updates: [fee(90)]});
    await send(expiring);
    operatorAtSlot((await operator.proposal(expiring.proposal)).deadlineSlot.addn(1));
    await send(await operator.resolve({market: f.market, proposal: expiring.proposal}));
    expect(await operator.pending(f.market)).to.equal(null);
    expect(sdkProgram.idl.instructions.some(ix=>/governance|parameterProposal|recoveryBallot/i.test(ix.name))).to.equal(false);
  });

  it("requires operator signatures regardless of LP balance and accepts authority transfers explicitly", async function () {
    const {f, operator, owner, metadata, send, fee} = await operatorFixture(252);
    const next = Keypair.generate();
    await connection.requestAirdrop(next.publicKey, LAMPORTS_PER_SOL);
    // Give another wallet a strict majority of transferable LP receipts.
    const holder = await createToken2022Ata(f.srlpMint, next.publicKey);
    await initializeYieldAccounts(f, next.publicKey, f.srlpMint, "srlp");
    await initializeLpTransferHook(f, f.srlpMint);
    const balance = (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    await send({transaction: new Transaction().add(await createTransferCheckedWithTransferHookInstruction(
      connection as any, f.ownerSrlpAccount, f.srlpMint, holder, owner, balance * 3n / 4n, 6, [], undefined, TOKEN_2022_PROGRAM_ID))});
    let error: unknown;
    try { await send(await operator.announce({market:f.market,payer:owner,operator:next.publicKey,metadata,updates:[fee(50)]}),[next]); } catch(e){error=e;}
    expect(String(error)).to.include("InvalidOperator");
    const transfer = await operator.announce({market:f.market,payer:owner,operator:owner,metadata,nextOperator:next.publicKey});
    await send(transfer);
    operatorAtSlot((await operator.proposal(transfer.proposal)).executeAfterSlot);
    error=undefined;
    try {await send(await operator.execute({market:f.market,proposal:transfer.proposal}));}catch(e){error=e;}
    expect(String(error)).to.include("InvalidOperator");
    expect((await operator.market(f.market)).operator.authority.equals(owner)).to.equal(true);
    await send(await operator.execute({market:f.market,proposal:transfer.proposal,acceptingOperator:next.publicKey}),[next]);
    expect((await operator.market(f.market)).operator.authority.equals(next.publicKey)).to.equal(true);
    error=undefined;
    try {await send(await operator.announce({market:f.market,payer:owner,operator:owner,metadata,updates:[fee(50)]}));}catch(e){error=e;}
    expect(String(error)).to.include("InvalidOperator");
    const renounce=await operator.announce({market:f.market,payer:owner,operator:next.publicKey,metadata,nextOperator:SystemProgram.programId});
    await send(renounce,[next]);operatorAtSlot((await operator.proposal(renounce.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:renounce.proposal}));
    expect((await operator.market(f.market)).operator.authority.equals(SystemProgram.programId)).to.equal(true);
  });

  it("composes operator authority through a program-owned PDA with a separate payer", async function () {
    const {f, operator, owner, metadata, send, fee} = await operatorFixture(253);
    const [actor] = PublicKey.findProgramAddressSync([Buffer.from("actor"), owner.toBuffer()], OPERATOR_ADAPTER_PROGRAM_ID);
    await send({transaction:new Transaction().add(SystemProgram.transfer({fromPubkey:owner,toPubkey:actor,lamports:LAMPORTS_PER_SOL}),
      new TransactionInstruction({programId:OPERATOR_ADAPTER_PROGRAM_ID,keys:[
        {pubkey:owner,isSigner:true,isWritable:true},{pubkey:actor,isSigner:false,isWritable:true},
        {pubkey:SystemProgram.programId,isSigner:false,isWritable:false}],data:Buffer.from([1])}))});
    const forward=(instruction:TransactionInstruction)=>new TransactionInstruction({programId:OPERATOR_ADAPTER_PROGRAM_ID,
      keys:[{pubkey:owner,isSigner:true,isWritable:true},{pubkey:actor,isSigner:false,isWritable:true},
        {pubkey:DUSK_PROGRAM_ID,isSigner:false,isWritable:false},...instruction.keys.map(meta=>({...meta,isSigner:meta.pubkey.equals(actor)?false:meta.isSigner}))],
      data:Buffer.concat([Buffer.from([0]),instruction.data])});
    const transfer=await operator.announce({market:f.market,payer:owner,operator:owner,metadata,nextOperator:actor});
    await send(transfer);operatorAtSlot((await operator.proposal(transfer.proposal)).executeAfterSlot);
    const acceptance=await operator.execute({market:f.market,proposal:transfer.proposal,acceptingOperator:actor});
    await send({transaction:new Transaction().add(...acceptance.setupInstructions,forward(acceptance.instruction))});
    expect((await operator.market(f.market)).operator.authority.equals(actor)).to.equal(true);
    expect(svm.getAccount(actor)!.owner.equals(OPERATOR_ADAPTER_PROGRAM_ID)).to.equal(true);
    const bundle=await operator.announce({market:f.market,payer:owner,operator:actor,metadata,updates:[fee(60)]});
    await send({transaction:new Transaction().add(forward(bundle.instruction))});
    expect((await operator.proposal(bundle.proposal)).rentRefund.equals(owner)).to.equal(true);
    operatorAtSlot((await operator.proposal(bundle.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:bundle.proposal}));
    expect((await operator.market(f.market)).config.swapFeeBps).to.equal(60);
    const cancelled=await operator.announce({market:f.market,payer:owner,operator:actor,metadata,updates:[fee(70)]});
    await send({transaction:new Transaction().add(forward(cancelled.instruction))});
    const cancel=await operator.cancel({market:f.market,proposal:cancelled.proposal,operator:actor});
    await send({transaction:new Transaction().add(forward(cancel.instruction))});
  });

  it("delegates settings to an optional manager while reserving ownership, revenue and proposal priority", async function () {
    const {f, operator, owner, metadata, send, fee} = await operatorFixture(250);
    const manager = Keypair.generate(), outsider = Keypair.generate();
    await connection.requestAirdrop(manager.publicKey, LAMPORTS_PER_SOL);
    expect((await operator.market(f.market)).operator.manager.equals(SystemProgram.programId)).to.equal(true);
    const appointment = await operator.announce({market:f.market,payer:owner,operator:owner,metadata,nextManager:manager.publicKey});
    await send(appointment);
    const rejects = async (action:()=>Promise<{transaction:Transaction}>, signer=manager, expected="InvalidOperator") => {
      let error:unknown;
      try {await send(await action(),[signer]);} catch(e){error=e;}
      expect(String(error)).to.include(expected);
    };
    await rejects(()=>operator.announce({market:f.market,payer:owner,operator:manager.publicKey,metadata,updates:[fee(45)]}));
    operatorAtSlot((await operator.proposal(appointment.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:appointment.proposal}));
    expect((await operator.market(f.market)).operator.manager.equals(manager.publicKey)).to.equal(true);
    for(const protectedFields of [{nextOperator:outsider.publicKey},{nextManager:outsider.publicKey},{revenueRecipient:outsider.publicKey},{interestShareBps:1}]) {
      await rejects(()=>operator.announce({market:f.market,payer:owner,operator:manager.publicKey,metadata,...protectedFields}));
    }
    const managed = await operator.announce({market:f.market,payer:owner,operator:manager.publicKey,metadata,updates:[fee(45)]});
    await send(managed,[manager]);
    expect((await operator.market(f.market)).operator.pendingAuthor.equals(manager.publicKey)).to.equal(true);
    operatorAtSlot((await operator.proposal(managed.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:managed.proposal}));
    expect((await operator.market(f.market)).config.swapFeeBps).to.equal(45);
    expect((await operator.market(f.market)).operator.revenueRecipient.equals(owner)).to.equal(true);
    const own = await operator.announce({market:f.market,payer:owner,operator:owner,metadata,updates:[fee(55)]});
    await send(own);
    await rejects(()=>operator.announce({market:f.market,payer:owner,operator:manager.publicKey,metadata,updates:[fee(65)]}),manager,"OperatorChangePending");
    await rejects(()=>operator.cancel({market:f.market,proposal:own.proposal,operator:manager.publicKey}));
    const replacement = await operator.announce({market:f.market,payer:owner,operator:owner,metadata,nextManager:SystemProgram.programId});
    await send(replacement);
    operatorAtSlot((await operator.proposal(replacement.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:replacement.proposal}));
    expect((await operator.market(f.market)).operator.manager.equals(SystemProgram.programId)).to.equal(true);
    await rejects(()=>operator.announce({market:f.market,payer:owner,operator:manager.publicKey,metadata,updates:[fee(65)]}));
  });

  it("revokes managers immediately, preserves operator bundles, and clears the delegate on every ownership handoff", async function () {
    const {f, operator, owner, metadata, send, fee} = await operatorFixture(249);
    const manager=Keypair.generate(), successor=Keypair.generate();
    await connection.requestAirdrop(manager.publicKey,LAMPORTS_PER_SOL);
    const appoint=async(nextManager:PublicKey)=>{
      const bundle=await operator.announce({market:f.market,payer:owner,operator:owner,metadata,nextManager});
      await send(bundle);operatorAtSlot((await operator.proposal(bundle.proposal)).executeAfterSlot);
      await send(await operator.execute({market:f.market,proposal:bundle.proposal}));
    };
    await appoint(manager.publicKey);
    const managed=await operator.announce({market:f.market,payer:owner,operator:manager.publicKey,metadata,updates:[fee(40)]});
    await send(managed,[manager]);
    let error:unknown;
    try{await send(await operator.removeManager({market:f.market,operator:manager.publicKey}),[manager]);}catch(e){error=e;}
    expect(String(error)).to.include("InvalidOperator");
    await send(await operator.removeManager({market:f.market,operator:owner}));
    trackV2Instruction("removeMarketManager",this.test?.title);
    let state=await operator.market(f.market);
    expect(state.operator.manager.equals(SystemProgram.programId)).to.equal(true);
    expect(await operator.pending(f.market)).to.equal(null);
    operatorAtSlot((await operator.proposal(managed.proposal)).executeAfterSlot);
    error=undefined;
    try{await send(await operator.execute({market:f.market,proposal:managed.proposal}));}catch(e){error=e;}
    expect(String(error)).to.include("OperatorProposalStale");
    await send(await operator.resolve({market:f.market,proposal:managed.proposal}));
    await appoint(manager.publicKey);
    const ownerBundle=await operator.announce({market:f.market,payer:owner,operator:owner,metadata,updates:[fee(60)]});
    await send(ownerBundle);
    await send(await operator.removeManager({market:f.market,operator:owner}));
    expect((await operator.pending(f.market))!.address.equals(ownerBundle.proposal)).to.equal(true);
    operatorAtSlot((await operator.proposal(ownerBundle.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:ownerBundle.proposal}));
    expect((await operator.market(f.market)).config.swapFeeBps).to.equal(60);
    // A self-delegate still authors as operator; clearing it preserves its bundle.
    await appoint(owner);
    const self=await operator.announce({market:f.market,payer:owner,operator:owner,metadata,updates:[fee(65)]});
    await send(self);await send(await operator.removeManager({market:f.market,operator:owner}));
    expect((await operator.pending(f.market))!.address.equals(self.proposal)).to.equal(true);
    await send(await operator.cancel({market:f.market,proposal:self.proposal,operator:owner}));
    await appoint(manager.publicKey);
    const handoff=await operator.announce({market:f.market,payer:owner,operator:owner,metadata,nextOperator:successor.publicKey});
    await send(handoff);operatorAtSlot((await operator.proposal(handoff.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:handoff.proposal,acceptingOperator:successor.publicKey}),[successor]);
    state=await operator.market(f.market);
    expect(state.operator.authority.equals(successor.publicKey)).to.equal(true);
    expect(state.operator.manager.equals(SystemProgram.programId)).to.equal(true);
    error=undefined;
    try{await send(await operator.announce({market:f.market,payer:owner,operator:manager.publicKey,metadata,updates:[fee(70)]}),[manager]);}catch(e){error=e;}
    expect(String(error)).to.include("InvalidOperator");
  });

  it("lets srLP leave before trading opens", async function () {
    const now = Number(svm.getClock().unixTimestamp);
    const config = marketConfig();
    config.startTime = new BN(now + 7 * 86_400);
    const f = await addBalancedLiquidity(246, config);
    const owner = payer.publicKey;

    // A week before trading opens, the seeder withdraws part of its srLP.
    const srlpBalance = async () => (await getAccount(connection as any, f.ownerSrlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const lpBefore = await srlpBalance();
    const tx = await program.methods.removeLiquidity({ srlpAmount: new BN(10_000),
      minBaseAmountOut: new BN(1), minQuoteAmountOut: new BN(1) }).accounts({
      market: f.market, futarchyAuthority, owner, baseMint: f.baseMint, quoteMint: f.quoteMint,
      srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
      ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
      baseYieldAccount: deriveYieldAccountAddress(f.market, owner, f.srlpMint, f.baseMint, "srlp")[0],
      quoteYieldAccount: deriveYieldAccountAddress(f.market, owner, f.srlpMint, f.quoteMint, "srlp")[0],
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID }).transaction();
    await connection.sendTransaction(tx, [payer]);
    expect(await srlpBalance()).to.equal(lpBefore - 10_000n);
    const removed = cpiEvent(tx, "liquidityRemoved");
    expect(removed.srlpAmount.toString()).to.equal("10000");
    expect(removed.baseOwnerCredit.gtn(0) && removed.quoteOwnerCredit.gtn(0)).to.equal(true);

    // Trading is still closed: the start did not move.
    const market = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
    expect(market.config.start_time.toNumber()).to.equal(now + 7 * 86_400);
  });

  // These three accounting cases borrow more than the default lane allows.
  // Use the actual noticed policy transition and wait for activation.
  const largerBorrowLane = () => riskLimitsParameterUpdate({
    maxHlpFundingBps: 3_000, overrides: { outflowCapBps: 3_000 },
  });

  it("pays the full operator entitlement when a sponsor covers transfer fees", async function () {
    const quote = await createTransferFeeMint(payer.publicKey, 6, 200, 10_000n);
    const base = await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, TOKEN_2022_PROGRAM_ID);
    const {f, operator, owner, metadata, send} = await operatorFixture(211, {base, quote});
    const beneficiary = Keypair.generate();
    const proposal = await operator.announce({market:f.market, payer:owner, operator:owner, metadata,
      interestShareBps:3_000, revenueRecipient:beneficiary.publicKey, updates:[largerBorrowLane()]});
    await send(proposal);
    operatorAtSlot((await operator.proposal(proposal.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market, proposal:proposal.proposal}));
    await protectionBorrow(f, 50_000, 25_000, 24_500);
    operatorAtSlot(svm.getClock().slot + 10n * 432_000n);
    // Seal the full credit before collecting from the old epoch.
    const handoff = await operator.announce({market:f.market, payer:owner, operator:owner, metadata, revenueRecipient:owner});
    await send(handoff);
    operatorAtSlot((await operator.proposal(handoff.proposal)).executeAfterSlot);
    const epoch = (await operator.market(f.market)).operator.revenueEpoch;
    await send(await operator.execute({market:f.market, proposal:handoff.proposal}));
    const params = {market:f.market, payer:owner, assetMint:quote, revenueEpoch:epoch, maxDebit:5};
    const unsigned = await operator.claim(params);
    expect(unsigned.recipientMustSign).to.equal(true);
    unsigned.instruction.keys.find(meta => meta.pubkey.equals(beneficiary.publicKey))!.isSigner = false;
    let failure: unknown;
    try { await send(unsigned); } catch (error) { failure = error; }
    expect(String(failure)).to.include("RecipientSignatureRequired");
    const sponsored = await operator.claim({...params, feeSponsor:owner});
    expect(sponsored.recipientMustSign).to.equal(false);
    const archiveBefore = (await operator.revenue(sponsored.revenue!)).claimable[1];
    await send(sponsored);
    const archiveAfter = (await operator.revenue(sponsored.revenue!)).claimable[1];
    const received = await getAccount(connection as any, sponsored.recipientAssetAccount, undefined, TOKEN_2022_PROGRAM_ID);
    expect(received.amount).to.equal(5n);
    expect(BigInt(archiveBefore.sub(archiveAfter).toString())).to.equal(received.amount);
  });

  it("seals credited operator interest at handoff and credits later accruals to the successor", async function () {
    const {f, sdkProgram, operator, owner, metadata, send} = await operatorFixture(254);
    const share=await operator.announce({market:f.market,payer:owner,operator:owner,metadata,interestShareBps:3_000, updates:[largerBorrowLane()]});
    await send(share);operatorAtSlot((await operator.proposal(share.proposal)).executeAfterSlot);
    await send(await operator.execute({market:f.market,proposal:share.proposal}));
    const repay=async(borrowPosition:PublicKey)=>{
      await send({transaction:await program.methods.repay({repayAmount:new BN(100_000)}).accounts({
        market:f.market,futarchyAuthority,owner,debtAssetMint:f.quoteMint,collateralAssetMint:f.baseMint,
        reserveVault:f.quoteReserveVault,ownerDebtAccount:f.ownerQuoteAccount,borrowPosition,
        referralPartner:null,referralAccrual:null,tokenProgram:TOKEN_PROGRAM_ID,token2022Program:TOKEN_2022_PROGRAM_ID,
        eventAuthority:eventAuthority(),program:DUSK_PROGRAM_ID,
      }).transaction()});
    };
    const first=await protectionBorrow(f);
    operatorAtSlot(svm.getClock().slot+10n*432_000n);
    await repay(first.borrowPosition);
    // Operator interest is credited at accrual, before any repayment.
    const operatorCredit=async()=>BigInt((await operator.market(f.market)).quoteSide.fees.ledger.operatorClaimable.toString());
    const firstCredit=await operatorCredit();
    expect(firstCredit>0n,`first credit ${firstCredit}`).to.equal(true);
    void sdkProgram;
    const second=await protectionBorrow(f, 50_000, 25_000);
    // Let the borrow accrue before announcing so both notice schedules collect interest.
    operatorAtSlot(svm.getClock().slot + 10n * 432_000n);
    const bob=Keypair.generate();await connection.requestAirdrop(bob.publicKey,LAMPORTS_PER_SOL);
    const transfer=await operator.announce({market:f.market,payer:owner,operator:owner,metadata,nextOperator:bob.publicKey});
    await send(transfer);operatorAtSlot((await operator.proposal(transfer.proposal)).executeAfterSlot);
    const execution=await operator.execute({market:f.market,proposal:transfer.proposal,acceptingOperator:bob.publicKey});
    expect(execution.setupInstructions.length).to.equal(1);
    await send(execution,[bob]);trackV2Instruction("initializeOperatorRevenue",this.test?.title);
    // The handoff seals everything credited so far to the outgoing recipient.
    expect(await operatorCredit()).to.equal(0n);
    // Interest that accrues after the handoff belongs to the successor.
    operatorAtSlot(svm.getClock().slot + 10n * 432_000n);
    await repay(second.borrowPosition);
    const bobCredit=await operatorCredit();
    expect(bobCredit>0n,`successor credit ${bobCredit}`).to.equal(true);
    const aliceClaim=await operator.claim({market:f.market,revenueEpoch:0,assetMint:f.quoteMint,payer:owner});
    expect(aliceClaim.recipient.equals(owner)).to.equal(true);
    const sealed=BigInt((await operator.revenue(aliceClaim.revenue!)).claimable[1]!.toString());
    expect(sealed>=firstCredit,`sealed ${sealed} first ${firstCredit}`).to.equal(true);
    const aliceBefore=(await getAccount(connection as any,aliceClaim.recipientAssetAccount)).amount;
    await send(aliceClaim);trackV2Instruction("claimOperatorRevenue",this.test?.title);
    expect((await getAccount(connection as any,aliceClaim.recipientAssetAccount)).amount-aliceBefore).to.equal(sealed);
    const bobClaim=await operator.claim({market:f.market,assetMint:f.quoteMint,payer:owner});
    expect(bobClaim.recipient.equals(bob.publicKey)).to.equal(true);
    await send(bobClaim);
    expect((await getAccount(connection as any,bobClaim.recipientAssetAccount)).amount).to.equal(bobCredit);
    expect(await operatorCredit()).to.equal(0n);
    let error:unknown;
    try{await operator.claim({market:f.market,revenueEpoch:0,assetMint:f.quoteMint,payer:owner});}catch(e){error=e;}
    expect(String(error)).to.include("no operator interest is claimable");
  });

  it("lets the operator take all interest left after the markup at a 10000 bps share", async function () {
    const {f, operator, owner, metadata, send} = await operatorFixture(256);
    // The program rejects a share above 100% even when a caller skips the SDK check.
    const state = await operator.market(f.market);
    const [overCapProposal] = deriveOperatorProposalAddress(f.market, state.operator.nextNonce, DUSK_PROGRAM_ID);
    const overCap = await operator.write.instruction("announceOperatorChange", {
      nonce: state.operator.nextNonce, expectedEpoch: state.operator.epoch, updates: [], nextOperator: null,
      nextManager: null, revenueRecipient: null, interestShareBps: 10_001, metadata,
    }, {accounts: {payer: owner, operator: owner, market: f.market, proposal: overCapProposal, systemProgram: SystemProgram.programId}});
    let error: unknown;
    try { await send({transaction: new Transaction().add(overCap)}); } catch (e) { error = e; }
    expect(String(error)).to.include("OperatorPolicyExceeded");
    let sdkError: unknown;
    try { await operator.announce({market: f.market, payer: owner, operator: owner, metadata, interestShareBps: 10_001}); } catch (e) { sdkError = e; }
    expect(String(sdkError)).to.include("must be 0–10000 bps");

    const share = await operator.announce({market: f.market, payer: owner, operator: owner, metadata, interestShareBps: 10_000});
    await send(share); operatorAtSlot((await operator.proposal(share.proposal)).executeAfterSlot);
    await send(await operator.execute({market: f.market, proposal: share.proposal}));
    expect((await operator.market(f.market)).operator.interestShareBps).to.equal(10_000);

    const {borrowPosition} = await protectionBorrow(f);
    operatorAtSlot(svm.getClock().slot + 10n * 432_000n);
    const lpBefore = (await operator.market(f.market)).quoteSide.fees;
    await send({transaction: await program.methods.repay({repayAmount: new BN(100_000)}).accounts({
      market: f.market, futarchyAuthority, owner, debtAssetMint: f.quoteMint, collateralAssetMint: f.baseMint,
      reserveVault: f.quoteReserveVault, ownerDebtAccount: f.ownerQuoteAccount, borrowPosition,
      referralPartner: null, referralAccrual: null, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction()});
    const after = await operator.market(f.market);
    // LPs are credited nothing; every accrued atom past the markup is
    // operator interest.
    const lp = after.quoteSide.fees;
    expect(lp.interestGrowthIndexQ64.toString()).to.equal(lpBefore.interestGrowthIndexQ64.toString());
    expect(lp.junior.interestGrowthQ64.toString()).to.equal(lpBefore.junior.interestGrowthQ64.toString());
    const operatorCash = BigInt(lp.ledger.operatorClaimable.toString());
    expect(operatorCash > 0n).to.equal(true);
    expect(BigInt(lp.ledger.credited.toString())).to.equal(operatorCash);
    const claim = await operator.claim({market: f.market, assetMint: f.quoteMint, payer: owner});
    const before = (await getAccount(connection as any, claim.recipientAssetAccount)).amount;
    await send(claim);
    expect((await getAccount(connection as any, claim.recipientAssetAccount)).amount - before).to.equal(operatorCash);
  });

  it("checkpoints numerically saturated mixed debt and permits repayment without reviving skipped interest", async function () {
    const config = marketConfig();
    config.irm.halfLifeMs = new BN(12 * 60 * 60 * 1_000);
    const f = await addBalancedLiquidity(255, config, {baseDeposit:1_000_000_000_000n, quoteDeposit:2_000_000_000_000n,
      minSrlp:1n, baseMint:5_000_000_000_000n, quoteMint:5_000_000_000_000n});
    const sdk = createDuskProgram({provider:program.provider});
    const operator = new DuskOperator(sdk);
    const share = await operator.announce({market:f.market, payer:payer.publicKey, operator:payer.publicKey,
      interestShareBps:3_000, updates:[largerBorrowLane()], metadata:{version:1,title:"Interest fee",descriptionUri:"ipfs://fee",descriptionSha256:Array(32).fill(7),descriptionLen:1}});
    await connection.sendTransaction(share.transaction,[payer]);
    operatorAtSlot((await operator.proposal(share.proposal)).executeAfterSlot);
    await connection.sendTransaction((await operator.execute({market:f.market,proposal:share.proposal})).transaction,[payer]);
    const {borrowPosition, positionId} = await protectionBorrow(f,1_000_000_000_000n,300_000_000_000n);
    await openQuoteDebtLeverage(f,100_000_000_000);
    operatorAtSlot(svm.getClock().slot + 60n * 432_000n);
    const repay = await program.methods.repay({repayAmount:new BN("100000000000")}).accounts({
      market:f.market,futarchyAuthority,owner:payer.publicKey,debtAssetMint:f.quoteMint,collateralAssetMint:f.baseMint,
      reserveVault:f.quoteReserveVault,ownerDebtAccount:f.ownerQuoteAccount,borrowPosition,
      referralPartner:null,referralAccrual:null,tokenProgram:TOKEN_PROGRAM_ID,token2022Program:TOKEN_2022_PROGRAM_ID,
      eventAuthority:eventAuthority(),program:DUSK_PROGRAM_ID,
    }).transaction();
    repay.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({units:1_400_000}));
    const measured = await connection.sendTransactionMeasured(repay,[payer]);
    expect(measured.computeUnits <= 1_400_000n).to.equal(true);
    const after = await operator.market(f.market);
    expect(BigInt(after.quoteSide.reserves.liveReserve.toString()) > 0xffff_ffff_ffff_ffffn).to.equal(true);
    const index = BigInt(after.debt.quoteBorrowIndexNad.toString());
    const publicDebt = (BigInt(after.debt.fixedQuoteShares.toString()) * index / 1_000_000_000n)
      + (BigInt(after.debt.isolatedQuoteShares.toString()) * index / 1_000_000_000n);
    const principal = BigInt(after.debt.fixedQuotePrincipal.toString()) + BigInt(after.debt.isolatedQuotePrincipal.toString());
    const ledger = marketInterestLedger(after, "quote");
    expect(ledger.publicRecognized).to.equal(publicDebt - principal);
    expect(ledger.protocolUnpaid <= ledger.publicRecognized + ledger.fundingRecognized).to.equal(true);
    expect(ledger.operatorClaimable > 0n && ledger.operatorClaimable <= ledger.credited).to.equal(true);
    expect(ledger.deficit).to.equal(0n);
    const deposit = await program.methods.depositCollateral({positionId,depositAmount:new BN(1)}).accounts({
      market:f.market,owner:payer.publicKey,assetMint:f.baseMint,collateralVault:f.baseCollateralVault,
      ownerAssetAccount:f.ownerBaseAccount,borrowPosition,tokenProgram:TOKEN_PROGRAM_ID,token2022Program:TOKEN_2022_PROGRAM_ID,
      systemProgram:SystemProgram.programId,eventAuthority:eventAuthority(),program:DUSK_PROGRAM_ID,
    }).transaction();
    svm.expireBlockhash(); await connection.sendTransaction(deposit,[payer]);
    const sameSlot = await operator.market(f.market);
    expect(sameSlot.debt.quoteBorrowIndexNad.eq(after.debt.quoteBorrowIndexNad)).to.equal(true);
    expect(marketInterestLedger(sameSlot, "quote").publicRecognized).to.equal(ledger.publicRecognized);
    // The operator claims what reserve cash and the outflow breaker's payout
    // lane allow (the repay raised cash faster than the floor follows); any
    // rest stays claimable.
    const claimable = marketInterestLedger(sameSlot, "quote").operatorClaimable;
    const cash = BigInt(sameSlot.quoteSide.reserves.cashReserve.toString());
    const outflow = program.coder.types.decode("previewOutflow", await simulateReturnData(
      await program.methods.previewOutflow().accounts({market:f.market,futarchyAuthority}).transaction())) as any;
    // Claims share the 75% lane with borrows: the side's borrow room.
    const room = [outflow.quote_borrow ?? outflow.quoteBorrow]
      .map((value: { toString(): string }) => BigInt(value.toString()));
    const paid = [claimable, cash, ...room].reduce((least, value) => (value < least ? value : least));
    const claim = await operator.claim({market:f.market,assetMint:f.quoteMint,payer:payer.publicKey,maxDebit:paid});
    svm.expireBlockhash(); await connection.sendTransaction(claim.transaction,[payer]);
    expect(marketInterestLedger(await operator.market(f.market), "quote").operatorClaimable).to.equal(claimable - paid);
    console.info(`saturated mixed-debt repayment: ${measured.computeUnits.toLocaleString()} CU`);
  });

  async function protectionBorrow(fixture: Awaited<ReturnType<typeof addBalancedLiquidity>>, depositAmount: number | bigint = 10_000, borrowAmount: number | bigint = 5_000, minimumOut = borrowAmount) {
    const positionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, positionId)[0];
    await connection.sendTransaction(await program.methods.depositCollateral({ positionId, depositAmount: new BN(depositAmount.toString()) }).accounts({
      market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint, collateralVault: fixture.baseCollateralVault,
      ownerAssetAccount: fixture.ownerBaseAccount, borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    await connection.sendTransaction(await program.methods.borrow({ borrowAmount: new BN(borrowAmount.toString()), minDebtAmountOut: new BN(minimumOut.toString()), minLiquidationCfBps: 0, referrer: null }).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: fixture.quoteMint, collateralAssetMint: fixture.baseMint,
      reserveVault: fixture.quoteReserveVault, ownerDebtAccount: fixture.ownerQuoteAccount, borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    return { positionId, borrowPosition };
  }

  it("accepts permissionless debt and collateral donations without granting withdrawal rights", async function () {
    const f = await addBalancedLiquidity(211);
    const { borrowPosition, positionId } = await protectionBorrow(f);
    const donor = Keypair.generate();
    await connection.requestAirdrop(donor.publicKey, LAMPORTS_PER_SOL);
    const donorBase = await createAccount(connection as any, payer, f.baseMint, donor.publicKey);
    const donorQuote = await createAccount(connection as any, payer, f.quoteMint, donor.publicKey);
    await mintTo(connection as any, payer, f.baseMint, donorBase, payer, 1_000);
    await mintTo(connection as any, payer, f.quoteMint, donorQuote, payer, 10_000);
    const positionBefore = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any;
    const donationAccounts = { market: f.market, owner: donor.publicKey, assetMint: f.baseMint, collateralVault: f.baseCollateralVault,
      ownerAssetAccount: donorBase, borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID };
    const donationTx = new Transaction().add(await new DuskWrite(createDuskProgram({provider: program.provider})).donateCollateralInstruction({
      market: f.market, owner: donor.publicKey, assetMint: f.baseMint, ownerAssetAccount: donorBase,
      borrowPosition, positionId, depositAmount: 100,
    }));
    donationTx.feePayer = donor.publicKey;
    await connection.sendTransaction(donationTx, [donor]);
    trackV2Instruction("donateCollateral", this.test?.title);
    expectCollateralDeposited(donationTx, borrowPosition);
    const donated = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any;
    expect(donated.base_collateral.toNumber()).to.equal(10_100);
    expect(donated.owner.equals(payer.publicKey)).to.equal(true);
    expect(donated.quote_liquidation_cf_bps).to.equal(positionBefore.quote_liquidation_cf_bps);
    expect(cpiEvent(donationTx, "marketCollateralDeposited").owner.equals(payer.publicKey)).to.equal(true);
    expect(cpiEvent(donationTx, "marketCollateralDeposited").metadata.signer.equals(donor.publicKey)).to.equal(true);
    const repayTx = await program.methods.repay({ repayAmount: new BN(10_000) }).accounts({
      market: f.market, futarchyAuthority, owner: donor.publicKey, debtAssetMint: f.quoteMint, collateralAssetMint: f.baseMint, reserveVault: f.quoteReserveVault,
      ownerDebtAccount: donorQuote, borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    repayTx.feePayer = donor.publicKey;
    await connection.sendTransaction(repayTx, [donor]);
    expectDebtUpdated(repayTx, borrowPosition);
    expect((await getAccount(connection as any, donorQuote)).amount).to.equal(5_000n);
    const debtEvent = cpiEvent(repayTx, "marketDebtUpdated");
    expect(debtEvent.owner.equals(payer.publicKey)).to.equal(true);
    expect(debtEvent.metadata.signer.equals(donor.publicKey)).to.equal(true);
    const sweepAccounts = { market: f.market, owner: payer.publicKey, borrowPosition, baseMint: f.baseMint, quoteMint: f.quoteMint,
      baseCollateralVault: f.baseCollateralVault, quoteCollateralVault: f.quoteCollateralVault, ownerBaseAccount: f.ownerBaseAccount,
      ownerQuoteAccount: f.ownerQuoteAccount, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID };
    let rejected = false;
    try {
      const tx = await program.methods.withdrawAllCollateral({ minBaseOut: new BN(0), minQuoteOut: new BN(0) }).accounts({ ...sweepAccounts, owner: donor.publicKey, ownerBaseAccount: donorBase, ownerQuoteAccount: donorQuote }).transaction();
      tx.feePayer = donor.publicKey;
      await connection.sendTransaction(tx, [donor]);
    } catch { rejected = true; }
    expect(rejected).to.equal(true);
    // A front-running dust donation is swept atomically with the owner's balance.
    const dust = await program.methods.donateCollateral({ depositAmount: new BN(1) }).accounts(donationAccounts).transaction();
    dust.feePayer = donor.publicKey;
    await connection.sendTransaction(dust, [donor]);
    expectCollateralDeposited(dust, borrowPosition);
    const before = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
    const sweepTx = await program.methods.withdrawAllCollateral({ minBaseOut: new BN(10_101), minQuoteOut: new BN(0) }).accounts(sweepAccounts).transaction();
    await connection.sendTransaction(sweepTx, [payer]);
    // The sweep always closes the position; its existing receipt identifies it.
    const sweep = cpiEvent(sweepTx, "debtFreePositionClosed");
    expect(sweep.position.equals(borrowPosition)).to.equal(true);
    expect(sweep.leverage).to.equal(false);
    trackV2Instruction("withdrawAllCollateral", this.test?.title);
    expect(svm.getAccount(borrowPosition)).to.equal(null);
    expect((await getAccount(connection as any, f.ownerBaseAccount)).amount - before).to.equal(10_101n);
  });

  it("both repayment interfaces cap an oversized maximum after token transfer fees", async function () {
    const tokenProgram = TOKEN_2022_PROGRAM_ID;
    const f = await addBalancedLiquidity(272, marketConfig(), {
      baseDeposit: 1_000_000_000, quoteDeposit: 2_000_000_000, minSrlp: 1,
      baseMint: 5_000_000_000, quoteMint: 5_000_000_000,
    }, 6, tokenProgram, {
      base: await createMint(connection as any, payer, payer.publicKey, null, 6, undefined, undefined, tokenProgram),
      quote: await createTransferFeeMint(payer.publicKey, 6, 100, 10_000n),
    });
    for (const method of ["addLeverageMargin", "repayLeverage"] as const) {
      const { leveragePosition } = await openQuoteDebtLeverage(f);
      const donor = Keypair.generate();
      await connection.requestAirdrop(donor.publicKey, LAMPORTS_PER_SOL);
      const donorQuote = await createAccount(connection as any, payer, f.quoteMint, donor.publicKey, Keypair.generate(), undefined, tokenProgram);
      const build = () => program.methods[method]({ debtAsset: 1, amount: new BN(100_000) }).accounts({
        market: f.market, futarchyAuthority, positionOwner: payer.publicKey, leveragePosition, debtMint: f.quoteMint,
        collateralMint: f.baseMint, debtReserveVault: f.quoteReserveVault, 
        ownerDebtAccount: donorQuote, referralPartner: null, referralAccrual: null, owner: donor.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: tokenProgram, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction();
      const before = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      const failed = await build(); failed.feePayer = donor.publicKey;
      let rejected = false;
      try { await connection.sendTransaction(failed, [donor]); } catch { rejected = true; }
      expect(rejected, "actual repayment still requires sufficient wallet balance").to.equal(true);
      expect((accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any).debt_shares.toString()).to.equal(before.debt_shares.toString());
      await mintTo(connection as any, payer, f.quoteMint, donorQuote, payer, 10_000, [], undefined, tokenProgram);
      svm.expireBlockhash();
      const reserveBefore = (await getAccount(connection as any, f.quoteReserveVault, undefined, tokenProgram)).amount;
      const tx = await build(); tx.feePayer = donor.publicKey;
      await connection.sendTransaction(tx, [donor]);
      trackV2Instruction(method, this.test?.title);
      const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
      const debit = 10_000n - (await getAccount(connection as any, donorQuote, undefined, tokenProgram)).amount;
      expect(debit > 0n && debit < 10_000n).to.equal(true);
      expect(debit).to.equal(BigInt(cpiEvent(tx, "leveragePositionUpdated").ownerDebit.toString()));
      expect((await getAccount(connection as any, f.quoteReserveVault, undefined, tokenProgram)).amount - reserveBefore).to.equal(BigInt(before.debt_principal.toString()));
      expect(after.debt_shares.toString()).to.equal("0");
      expect(after.collateral_amount.toString()).to.equal(before.collateral_amount.toString());
    }
  });

  it("fully repays someone else's leverage without selling their collateral", async function () {
    const f = await addBalancedLiquidity(212);
    const { leveragePosition, leverageCollateralVault } = await openQuoteDebtLeverage(f);
    const donor = Keypair.generate();
    await connection.requestAirdrop(donor.publicKey, LAMPORTS_PER_SOL);
    const donorQuote = await createAccount(connection as any, payer, f.quoteMint, donor.publicKey);
    await mintTo(connection as any, payer, f.quoteMint, donorQuote, payer, 10_000);
    const before = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    // The maximum exceeds the wallet balance; only outstanding debt is paid.
    const donorBefore = (await getAccount(connection as any, donorQuote)).amount;
    const tx = await program.methods.repayLeverage({ debtAsset: 1, amount: new BN(100_000) }).accounts({
      market: f.market, futarchyAuthority, positionOwner: payer.publicKey, leveragePosition, debtMint: f.quoteMint,
      collateralMint: f.baseMint,
      debtReserveVault: f.quoteReserveVault, ownerDebtAccount: donorQuote,
      referralPartner: null, referralAccrual: null, owner: donor.publicKey, tokenProgram: TOKEN_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    tx.feePayer = donor.publicKey;
    await connection.sendTransaction(tx, [donor]);
    trackV2Instruction("repayLeverage", this.test?.title);
    const after = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(after.debt_shares.toString()).to.equal("0");
    expect(after.collateral_amount.toString()).to.equal(before.collateral_amount.toString());
    const donorDebit = donorBefore - (await getAccount(connection as any, donorQuote)).amount;
    expect(donorDebit > 0n && donorDebit < donorBefore).to.equal(true);
    expect(donorDebit).to.equal(BigInt(cpiEvent(tx, "leveragePositionUpdated").ownerDebit.toString()));
    expect(cpiEvent(tx, "leveragePositionUpdated").owner.equals(payer.publicKey)).to.equal(true);
    expect(cpiEvent(tx, "leveragePositionUpdated").metadata.signer.equals(donor.publicKey)).to.equal(true);
    const baseBefore = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
    const withdrawTx = (minCollateralOut: bigint) => program.methods.withdrawRepaidLeverage({ minCollateralOut: new BN(minCollateralOut.toString()) }).accounts({
      market: f.market, owner: payer.publicKey, leveragePosition, collateralMint: f.baseMint, collateralVault: leverageCollateralVault,
      ownerCollateralAccount: f.ownerBaseAccount, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    const collateral = BigInt(before.collateral_amount.toString());
    // With 7 atoms of breaker room left on the collateral side, the
    // withdrawal pays 7 and the rest stays in the open position.
    squeezeOutflowRoom(f.market, 0, 7n);
    const partial = await withdrawTx(7n);
    await connection.sendTransaction(partial, [payer]);
    trackV2Instruction("withdrawRepaidLeverage", this.test?.title);
    const held = accountCoder.decode("LeveragePosition", Buffer.from(svm.getAccount(leveragePosition)!.data)) as any;
    expect(BigInt(held.collateral_amount.toString())).to.equal(collateral - 7n);
    expect(BigInt(cpiEvent(partial, "repaidLeveragePartlyWithdrawn").collateralRemaining.toString())).to.equal(collateral - 7n);
    expect((await getAccount(connection as any, f.ownerBaseAccount)).amount - baseBefore).to.equal(7n);
    // Once the room has refilled, the next withdrawal empties and closes it.
    standOutflowBalances(f.market);
    svm.expireBlockhash();
    const full = await withdrawTx(collateral - 7n);
    await connection.sendTransaction(full, [payer]);
    expect(cpiEvent(full, "debtFreePositionClosed").baseReceived.toString()).to.equal((collateral - 7n).toString());
    expect(svm.getAccount(leveragePosition)).to.equal(null);
    expect((await getAccount(connection as any, f.ownerBaseAccount)).amount - baseBefore).to.equal(collateral);
  });

  for (const { kind, concentrated, accrue } of [
    { kind: "srlp", concentrated: false, accrue: false },
    { kind: "hlp", concentrated: false, accrue: false },
    { kind: "hlp", concentrated: true, accrue: false },
    { kind: "hlp", concentrated: true, accrue: true },
  ] as const) {
    for (const action of [0, 1, 2]) {
      it(`protects ${action === 2 ? "leverage" : action === 1 ? "borrow collateral" : "borrow debt"} with ${concentrated ? "concentrated " : ""}${kind}${accrue ? " after interest accrual" : ""}, rolls back failed execution, and refunds cancellation`, async function () {
        const partialLeverage = concentrated && !accrue && action === 2;
        const config = marketConfig();
        if (concentrated) {
          config.amm.peakAmplificationNad = new BN("4000000000");
          config.amm.coreHalfWidthBps = 100;
          config.amm.fadeWidthBps = 400;
        }
        const f = await addBalancedLiquidity(213 + action, config, concentrated ? {
          baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1,
          baseMint: 500_000_000, quoteMint: 500_000_000,
        } : undefined);
        let lpMint = f.srlpMint;
        let ownerLpAccount = f.ownerSrlpAccount;
        let hlpSrlpAccount: PublicKey | null = null;
        if (kind === "hlp") {
          // This fixture opens a vault at exactly the day's hLP funding limit; lift it.
          rewriteMarket(f.market, (market) => { market.hlp_funding_limit.max_daily_bps = 65_535; });
          if (action === 1) {
            const hedge = await openBaseHedge(f, 20_000);
            lpMint = f.baseHlpMint;
            ownerLpAccount = hedge.ownerBaseHlpAccount;
            hlpSrlpAccount = hedge.hlpSrlpAccount;
          } else {
            const hedge = await openQuoteHedge(f, 20_000);
            lpMint = f.quoteHlpMint;
            ownerLpAccount = hedge.ownerQuoteHlpAccount;
            hlpSrlpAccount = hedge.hlpSrlpAccount;
          }
        }
        const leveragePosition = action === 2 ? (await openQuoteDebtLeverage(f, 1_000, kind === "hlp" ? hlpSwapAccounts(f) : [])).leveragePosition : null;
        const borrowPosition = action < 2 ? (await protectionBorrow(f)).borrowPosition : null;
        const position = (leveragePosition ?? borrowPosition)!;
        const keeper = Keypair.generate();
        await connection.requestAirdrop(keeper.publicKey, LAMPORTS_PER_SOL);
        const paymentMint = action === 1 ? f.baseMint : f.quoteMint;
        const keeperPaymentAccount = await createAccount(connection as any, payer, paymentMint, keeper.publicKey);
        await mintTo(connection as any, payer, paymentMint, keeperPaymentAccount, payer, 100_000);
        const orderId = new BN((accrue ? 400 : concentrated ? 300 : kind === "srlp" ? 100 : 200) + action);
        const order = PublicKey.findProgramAddressSync([Buffer.from("protection_order"), payer.publicKey.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
        await initializeLpTransferHook(f, lpMint);
        const custodyLpAccount = await createToken2022Ata(lpMint, order);
        const custodyBaseAccount = await createAccount(connection as any, payer, f.baseMint, order, Keypair.generate());
        const custodyQuoteAccount = await createAccount(connection as any, payer, f.quoteMint, order, Keypair.generate());
        const yieldAccounts = await initializeYieldAccounts(f, order, lpMint, kind);
        const hookAccounts = (sourceOwner: PublicKey, destinationOwner: PublicKey) => buildLpTransferHookAccountMetas({
          lpMint, market: f.market, sourceOwner, destinationOwner, baseMint: f.baseMint, quoteMint: f.quoteMint, tokenKind: kind,
        });
        const create = await leverageDelegateProgram.methods.createProtectionOrder({ orderId, action, debtAsset: 1,
          lpAmount: new BN(12_000), maxLpPerExecution: new BN(10_000), maxPaymentPerExecution: new BN(10_000),
          triggerHealthBps: new BN(action === 1 ? 40_000 : partialLeverage ? 20_000 : 1_000_000),
          targetHealthBps: new BN(action === 1 ? 40_001 : partialLeverage ? 25_000 : 1_000_001),
          minPaymentPerLpNad: new BN(100_000_000), keeperFeeBps: 100, expiresAt: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600),
        }).accounts({ market: f.market, borrowPosition, leveragePosition, lpMint, baseMint: f.baseMint, quoteMint: f.quoteMint,
          order, ownerLpAccount, custodyLpAccount, ...yieldAccounts, owner: payer.publicKey, duskEventAuthority: eventAuthority(),
          duskProgram: DUSK_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
        }).remainingAccounts(hookAccounts(payer.publicKey, order)).transaction();
        await connection.sendTransaction(create, [payer]);
        const lpTransfer = (sourceOwner: PublicKey, destinationOwner: PublicKey, amount: bigint) => ({
          market: f.market, lpMint, tokenKind: kind === "srlp" ? 0 : 1, sourceOwner, destinationOwner, amount,
        });
        expectLpTransferred(create, lpTransfer(payer.publicKey, order, 12_000n));
        const preview = async () => (await simulateReturnData(await leverageDelegateProgram.methods.previewProtectionOrder()
          .accounts({ order, market: f.market, borrowPosition, leveragePosition, collateralMint: f.baseMint }).transaction(), LEVERAGE_DELEGATE_PROGRAM_ID)).readBigUInt64LE();
        const healthBefore = await preview();
        expect(healthBefore > 10_000n).to.equal(true);
        const manageAccounts = { order, lpMint, custodyLpAccount, ownerLpAccount, owner: payer.publicKey, token2022Program: TOKEN_2022_PROGRAM_ID };
        const fund = await leverageDelegateProgram.methods.fundProtectionOrder({ lpAmount: new BN(1_000) }).accounts(manageAccounts)
          .remainingAccounts(hookAccounts(payer.publicKey, order)).transaction();
        await connection.sendTransaction(fund, [payer]);
        expectLpTransferred(fund, lpTransfer(payer.publicKey, order, 1_000n));
        if (accrue) svm.warpToSlot(svm.getClock().slot + 1_000_000n);
        const feeRecipient = await orderFeeRecipient(paymentMint);
        const executeAccounts = { protocolFee: { feeRecipient }, order, market: f.market, futarchyAuthority, borrowPosition, leveragePosition, positionOwner: payer.publicKey,
          baseMint: f.baseMint, quoteMint: f.quoteMint, lpMint, srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
          paymentVault: action === 1 ? f.baseCollateralVault : f.quoteReserveVault,
          hlpSrlpAccount, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount, ...yieldAccounts,
          ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, keeperPaymentAccount,
          referralPartner: null, referralAccrual: null, keeper: keeper.publicKey,
          duskEventAuthority: eventAuthority(), duskProgram: DUSK_PROGRAM_ID, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        };
        let lastTx: Transaction | undefined;
        const execute = async (lpAmount: number, paymentAmount: number, overrides = {}) => {
          svm.expireBlockhash();
          const ix = await new DuskProtectionOrders(createLeverageDelegateProgram({ provider: program.provider })).executeInstruction(
            { lpAmount, paymentAmount }, { ...executeAccounts, ...overrides });
          const tx = new Transaction().add(ix);
          lastTx = tx;
          // This accrued concentrated repayment, which also settles the vaults'
          // funding first, measured about 0.68–0.73M units. Request 1.38M
          // explicitly, as for every accrued debt case, below Solana's cap.
          if (accrue && action === 0) {
            tx.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_380_000 }));
          }
          tx.feePayer = keeper.publicKey;
          if (!(accrue && action === 0)) return connection.sendTransaction(tx, [keeper]);
          const budget = new ComputeBudget();
          budget.computeUnitLimit = 1_380_000n;
          svm.withComputeBudget(budget);
          try {
            return await connection.sendTransaction(tx, [keeper]);
          } finally {
            const standardBudget = new ComputeBudget();
            standardBudget.computeUnitLimit = LITESVM_COMPUTE_UNIT_LIMIT;
            svm.withComputeBudget(standardBudget);
          }
        };
        const assertNoProtocolFee = async () => expect((await getAccount(connection as any, feeRecipient)).amount).to.equal(0n);
        const beforeOrder = Buffer.from(svm.getAccount(order)!.data);
        const beforePosition = Buffer.from(svm.getAccount(position)!.data);
        const beforeKeeper = (await getAccount(connection as any, keeperPaymentAccount)).amount;
        // A tiny payment cannot authorize the planned LP burn or restore target health.
        let rejected = false;
        try { await execute(1_000, 1); } catch { rejected = true; }
        expect(rejected).to.equal(true);
        expect(Buffer.from(svm.getAccount(order)!.data).equals(beforeOrder)).to.equal(true);
        expect(Buffer.from(svm.getAccount(position)!.data).equals(beforePosition)).to.equal(true);
        expect((await getAccount(connection as any, keeperPaymentAccount)).amount).to.equal(beforeKeeper);
        rejected = false;
        try { await execute(10_001, 10_000); } catch { rejected = true; }
        expect(rejected).to.equal(true);
        // Repayment happens before withdrawal. Insufficient redemption output must
        // still undo the keeper's payment and every debt/accounting mutation.
        rejected = false;
        try { await execute(1, 10_000); } catch { rejected = true; }
        expect(rejected).to.equal(true);
        expect(Buffer.from(svm.getAccount(position)!.data).equals(beforePosition)).to.equal(true);
        expect((await getAccount(connection as any, keeperPaymentAccount)).amount).to.equal(beforeKeeper);
        // Enough LP to reimburse the keeper, but not enough payment to reach
        // the sponsor's target: the final post-redemption check must revert all.
        rejected = false;
        try { await execute(200, 100); } catch { rejected = true; }
        expect(rejected).to.equal(true);
        expect(Buffer.from(svm.getAccount(position)!.data).equals(beforePosition)).to.equal(true);
        expect((await getAccount(connection as any, custodyLpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(13_000n);
        expect((await getAccount(connection as any, keeperPaymentAccount)).amount).to.equal(beforeKeeper);
        const lpBurn = action === 2 ? 1_300 : action === 1 ? 8_000 : kind === "hlp" ? 6_000 : 4_000;
        const payment = action === 1 ? 5_000 : partialLeverage ? 500 : 10_000;
        await assertNoProtocolFee();
        // An executor cannot redirect protocol revenue into their own wallet.
        rejected = false;
        try { await execute(lpBurn, payment, { protocolFee: { feeRecipient: keeperPaymentAccount } }); } catch { rejected = true; }
        expect(rejected).to.equal(true);
        expect(Buffer.from(svm.getAccount(position)!.data).equals(beforePosition)).to.equal(true);
        await assertNoProtocolFee();
        if (kind === "hlp") {
          // Without both vaults' srLP accounts first the delegate refuses an
          // hLP protection exit, which would otherwise sell for unpaid funding.
          svm.expireBlockhash();
          const bare = await leverageDelegateProgram.methods
            .executeProtectionOrder({ lpAmount: new BN(lpBurn), paymentAmount: new BN(payment) })
            .accountsStrict({ ...executeAccounts, duskProgram: DUSK_PROGRAM_ID, duskEventAuthority: eventAuthority(),
              tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID } as any)
            .instruction();
          const tx = new Transaction().add(bare);
          if (accrue && action === 0) tx.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_380_000 }));
          tx.feePayer = keeper.publicKey;
          await rejectsWith(() => connection.sendTransaction(tx, [keeper]), "HlpSettlementAccountsRequired");
        }
        const executeSignature = await execute(lpBurn, payment);
        const executionMeta = svm.getTransaction(Buffer.from(executeSignature, "base64")) as any;
        const protectionEvents = [...new anchor.EventParser(LEVERAGE_DELEGATE_PROGRAM_ID,
          new anchor.BorshCoder(leverageDelegateIdl)).parseLogs(executionMeta.logs())]
          .filter((event) => event.name === "ProtectionExecuted");
        expect(protectionEvents).to.have.length(1);
        if (kind === "hlp" && accrue) {
          // An hLP protection exit settles the vaults' funding first: the SDK
          // passes both vaults' srLP accounts and the delegate forwards them.
          const names = cpiEvents(lastTx!).map((event) => event.name);
          const settledAt = names.indexOf("hlpRebalanced"), closedAt = names.indexOf("hlpClosed");
          expect(settledAt >= 0 && closedAt > settledAt, names.join(",")).to.equal(true);
        }
        const executionHealth = BigInt((protectionEvents[0].data as any).health_after_bps.toString());
        const paidProtocolFee = (await getAccount(connection as any, feeRecipient)).amount;
        expect(paidProtocolFee > 0n).to.equal(true);
        // The sponsor pays the surcharge; the keeper keeps its full 1% reward.
        const keeperReward = (await getAccount(connection as any, keeperPaymentAccount)).amount - beforeKeeper;
        if (action === 1) {
          expect(paidProtocolFee).to.equal(5n);
          expect(keeperReward).to.equal(50n);
        } else if (!accrue) {
          const credited = action === 2 ? (partialLeverage ? 500n : 1_000n) : 5_000n;
          expect(paidProtocolFee).to.equal((credited + 999n) / 1_000n);
          expect(keeperReward).to.equal(credited / 100n);
        }

        // The event reports the same post-execution health the preview sees;
        // full repayments are debt-free and skip the second Market decode.
        const healthAfter = await preview();
        expect(healthAfter > healthBefore).to.equal(true);
        expect(executionHealth).to.equal(healthAfter);
        if (action === 0 || (action === 2 && !partialLeverage)) {
          expect(executionHealth).to.equal(0xffffffffffffffffn);
        } else {
          expect(executionHealth < 0xffffffffffffffffn).to.equal(true);
        }
        const afterKeeper = (await getAccount(connection as any, keeperPaymentAccount)).amount;
        expect(afterKeeper > beforeKeeper).to.equal(true);
        const orderState = new anchor.BorshAccountsCoder(leverageDelegateIdl).decode("ProtectionOrder", Buffer.from(svm.getAccount(order)!.data)) as any;
        expect(orderState.remaining_lp.toNumber()).to.equal(13_000 - lpBurn);
        expect((await getAccount(connection as any, custodyBaseAccount)).amount).to.equal(0n);
        expect((await getAccount(connection as any, custodyQuoteAccount)).amount).to.equal(0n);
        const positionState = accountCoder.decode(action === 2 ? "LeveragePosition" : "BorrowPosition", Buffer.from(svm.getAccount(position)!.data)) as any;
        if (action === 0) expect(positionState.fixed_quote_shares.toString()).to.equal("0");
        if (action === 1) expect(positionState.base_collateral.toNumber()).to.equal(15_000);
        if (action === 2) expect(positionState.debt_shares.toString()).to.equal(partialLeverage ? "500" : "0");
        const beforeUnneededExecution = (await getAccount(connection as any, keeperPaymentAccount)).amount;
        rejected = false;
        try { await execute(lpBurn, payment); } catch { rejected = true; }
        expect(rejected).to.equal(true);
        expect((await getAccount(connection as any, keeperPaymentAccount)).amount).to.equal(beforeUnneededExecution);
        expect((await getAccount(connection as any, feeRecipient)).amount).to.equal(paidProtocolFee);
        let totalLpBurned = lpBurn;
        if (action === 0) {
          // Recurring coverage deliberately includes newly borrowed debt; it
          // still consumes the same finite, sponsor-funded share allowance.
          await connection.sendTransaction(await program.methods.borrow({ borrowAmount: new BN(5_000), minDebtAmountOut: new BN(5_000), minLiquidationCfBps: 0, referrer: null }).accounts({
            market: f.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: f.quoteMint, collateralAssetMint: f.baseMint,
            reserveVault: f.quoteReserveVault, ownerDebtAccount: f.ownerQuoteAccount, borrowPosition, referralPartner: null, referralAccrual: null,
            tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
          }).transaction(), [payer]);
          await execute(lpBurn, payment);
          totalLpBurned += lpBurn;
          const repeated = new anchor.BorshAccountsCoder(leverageDelegateIdl).decode("ProtectionOrder", Buffer.from(svm.getAccount(order)!.data)) as any;
          expect(repeated.remaining_lp.toNumber()).to.equal(13_000 - totalLpBurned);
        }
        const ownerBeforeCancel = (await getAccount(connection as any, ownerLpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
        const cancel = await leverageDelegateProgram.methods.cancelProtectionOrder().accounts(manageAccounts)
          .remainingAccounts(hookAccounts(order, payer.publicKey)).transaction();
        await connection.sendTransaction(cancel, [payer]);
        expectLpTransferred(cancel, lpTransfer(order, payer.publicKey, BigInt(13_000 - totalLpBurned)));
        expect((await getAccount(connection as any, ownerLpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount - ownerBeforeCancel).to.equal(BigInt(13_000 - totalLpBurned));
        expect((await getAccount(connection as any, custodyLpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
        rejected = false;
        try { await execute(1, 1); } catch { rejected = true; }
        expect(rejected).to.equal(true);
      });
    }
  }

  // An srLP-funded borrow-repayment order on `protectionBorrow`'s position.
  async function srlpProtectionOrder(f: Awaited<ReturnType<typeof addBalancedLiquidity>>, borrowPosition: PublicKey,
    orderId: anchor.BN, limits: { lpAmount: number; maxLpPerExecution: number; maxPaymentPerExecution: number }) {
    const order = PublicKey.findProgramAddressSync([Buffer.from("protection_order"), payer.publicKey.toBuffer(),
      orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
    await initializeLpTransferHook(f, f.srlpMint);
    const custodyLpAccount = await createToken2022Ata(f.srlpMint, order);
    // Asset custody at the order's associated token accounts, as the SDK sets it up.
    const custodyBaseAccount = getAssociatedTokenAddressSync(f.baseMint, order, true);
    const custodyQuoteAccount = getAssociatedTokenAddressSync(f.quoteMint, order, true);
    await connection.sendTransaction(new Transaction().add(
      createAssociatedTokenAccountIdempotentInstruction(payer.publicKey, custodyBaseAccount, order, f.baseMint),
      createAssociatedTokenAccountIdempotentInstruction(payer.publicKey, custodyQuoteAccount, order, f.quoteMint),
    ), [payer]);
    const yieldAccounts = await initializeYieldAccounts(f, order, f.srlpMint, "srlp");
    const hookAccounts = (sourceOwner: PublicKey, destinationOwner: PublicKey) => buildLpTransferHookAccountMetas({
      lpMint: f.srlpMint, market: f.market, sourceOwner, destinationOwner, baseMint: f.baseMint, quoteMint: f.quoteMint, tokenKind: "srlp",
    });
    // Only full repayment reaches this target.
    await connection.sendTransaction(await leverageDelegateProgram.methods.createProtectionOrder({ orderId, action: 0, debtAsset: 1,
      lpAmount: new BN(limits.lpAmount), maxLpPerExecution: new BN(limits.maxLpPerExecution),
      maxPaymentPerExecution: new BN(limits.maxPaymentPerExecution), triggerHealthBps: new BN(1_000_000),
      targetHealthBps: new BN(1_000_001), minPaymentPerLpNad: new BN(100_000_000), keeperFeeBps: 100,
      expiresAt: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600),
    }).accounts({ market: f.market, borrowPosition, leveragePosition: null, lpMint: f.srlpMint, baseMint: f.baseMint,
      quoteMint: f.quoteMint, order, ownerLpAccount: f.ownerSrlpAccount, custodyLpAccount, ...yieldAccounts, owner: payer.publicKey,
      duskEventAuthority: eventAuthority(), duskProgram: DUSK_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId,
    }).remainingAccounts(hookAccounts(payer.publicKey, order)).transaction(), [payer]);
    const cancel = async () => {
      svm.expireBlockhash();
      return connection.sendTransaction(await leverageDelegateProgram.methods.cancelProtectionOrder()
        .accounts({ order, lpMint: f.srlpMint, custodyLpAccount, ownerLpAccount: f.ownerSrlpAccount, owner: payer.publicKey,
          token2022Program: TOKEN_2022_PROGRAM_ID })
        .remainingAccounts(hookAccounts(order, payer.publicKey)).transaction(), [payer]);
    };
    return { order, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount, yieldAccounts, cancel };
  }

  async function rejectsWith(send: () => Promise<unknown>, error: string) {
    svm.expireBlockhash();
    let failure: unknown;
    try { await send(); } catch (caught) { failure = caught; }
    expect(String(failure)).to.include(error);
  }

  // On an oracle-guided market an hLP protection execution that leaves debt
  // checks health again after its payment, which needs more than the default
  // 32 KiB heap; the delegate's allocator uses the frame the transaction
  // requests, and the SDK's executeTransaction requests 256 KiB.
  for (const [action, referral] of [[1, false], [0, true]] as const) {
    it(`executes a guided-market hLP protection order that leaves debt (action ${action}${referral ? ", referred" : ""})`, async function () {
      const config = marketConfig();
      config.amm.peakAmplificationNad = new BN(4_000_000_000);
      config.amm.coreHalfWidthBps = 1000;
      config.amm.fadeWidthBps = 4000;
      const oracle = normalizedTestOracle(5_000);
      const metas = oracle.metas;
      const f = await addBalancedLiquidity(9320 + action, config, {
        baseDeposit: 100_000_000n, quoteDeposit: 200_000_000n, minSrlp: 1, baseMint: 1_000_000_000n, quoteMint: 2_000_000_000n,
      }, 6, TOKEN_PROGRAM_ID, undefined, async (fx) => oracle.publish(fx), oracle.policy);
      rewriteMarket(f.market, (m) => { m.hlp_funding_limit.max_daily_bps = 65_535; });
      const bh: any = await openBaseHedge(f, 2_000_000n, undefined, metas);
      const qh: any = await openQuoteHedge(f, 4_000_000n, undefined, metas);
      let referralPartner: PublicKey | null = null, referralAccrual: PublicKey | null = null;
      if (referral) {
        referralPartner = await configureReferralPartner(payer.publicKey, 5_000);
        referralAccrual = await initializeReferralAccrual(payer.publicKey, f.market, f.quoteMint);
      }
      const positionId = Keypair.generate().publicKey;
      const borrowPosition = deriveBorrowPositionAddress(f.market, payer.publicKey, positionId)[0];
      await connection.sendTransaction(await program.methods.depositCollateral({ positionId, depositAmount: new BN(100_000) }).accounts({
        market: f.market, owner: payer.publicKey, assetMint: f.baseMint, collateralVault: f.baseCollateralVault,
        ownerAssetAccount: f.ownerBaseAccount, borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
        systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).remainingAccounts(metas).transaction(), [payer]);
      const borrow = await program.methods.borrow({ borrowAmount: new BN(50_000), minDebtAmountOut: new BN(1), minLiquidationCfBps: 0, referrer: referral ? payer.publicKey : null }).accounts({
        market: f.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: f.quoteMint, collateralAssetMint: f.baseMint,
        reserveVault: f.quoteReserveVault, ownerDebtAccount: f.ownerQuoteAccount, borrowPosition, referralPartner, referralAccrual,
        tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).remainingAccounts(metas).transaction();
      borrow.instructions.unshift(ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }));
      await connection.sendTransaction(borrow, [payer]);
      const lpMint = action === 1 ? f.baseHlpMint : f.quoteHlpMint;
      const hedge: any = action === 1 ? bh : qh;
      const ownerLpAccount = action === 1 ? hedge.ownerBaseHlpAccount : hedge.ownerQuoteHlpAccount;
      const keeper = Keypair.generate();
      await connection.requestAirdrop(keeper.publicKey, LAMPORTS_PER_SOL);
      const paymentMint = action === 1 ? f.baseMint : f.quoteMint;
      const keeperPaymentAccount = await createAccount(connection as any, payer, paymentMint, keeper.publicKey);
      await mintTo(connection as any, payer, paymentMint, keeperPaymentAccount, payer, 10_000_000);
      const orderId = new BN(9320 + action);
      const order = PublicKey.findProgramAddressSync([Buffer.from("protection_order"), payer.publicKey.toBuffer(), orderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
      await initializeLpTransferHook(f, lpMint);
      const custodyLpAccount = await createToken2022Ata(lpMint, order);
      const custodyBaseAccount = await createAccount(connection as any, payer, f.baseMint, order, Keypair.generate());
      const custodyQuoteAccount = await createAccount(connection as any, payer, f.quoteMint, order, Keypair.generate());
      const yieldAccounts = await initializeYieldAccounts(f, order, lpMint, "hlp");
      const maxPay = action === 1 ? 5_000 : 500;
      await connection.sendTransaction(await leverageDelegateProgram.methods.createProtectionOrder({ orderId, action, debtAsset: 1,
        lpAmount: new BN(1_000_000), maxLpPerExecution: new BN(1_000_000), maxPaymentPerExecution: new BN(maxPay),
        triggerHealthBps: new BN("18446744073709551614"), targetHealthBps: new BN("18446744073709551615"),
        minPaymentPerLpNad: new BN(1), keeperFeeBps: 100, expiresAt: new BN(svm.getClock().unixTimestamp.toString()).addn(36_000_000),
      }).accounts({ market: f.market, borrowPosition, leveragePosition: null, lpMint, baseMint: f.baseMint, quoteMint: f.quoteMint,
        order, ownerLpAccount, custodyLpAccount, ...yieldAccounts, owner: payer.publicKey, duskEventAuthority: eventAuthority(),
        duskProgram: DUSK_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      }).remainingAccounts([...buildLpTransferHookAccountMetas({ lpMint, market: f.market, sourceOwner: payer.publicKey, destinationOwner: order,
        baseMint: f.baseMint, quoteMint: f.quoteMint, tokenKind: "hlp" }), ...metas]).transaction(), [payer]);
      // Funding accrues with no trade; the oracle reports again.
      svm.warpToSlot(svm.getClock().slot + 1_000_000n);
      const now = svm.getClock(); now.unixTimestamp += 400_000n; svm.setClock(now);
      const oracleAccount = svm.getAccount(oracle.key)!, data = Buffer.from(oracleAccount.data);
      data.writeBigInt64LE(now.unixTimestamp, 120); data.writeBigUInt64LE(now.slot, 128); data.writeBigUInt64LE(data.readBigUInt64LE(136) + 1n, 136);
      svm.setAccount(oracle.key, { ...oracleAccount, data });
      const executeAccounts = { protocolFee: { feeRecipient: await orderFeeRecipient(paymentMint) }, order, market: f.market, futarchyAuthority,
        borrowPosition, leveragePosition: null, positionOwner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, lpMint, srlpMint: f.srlpMint,
        baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, paymentVault: action === 1 ? f.baseCollateralVault : f.quoteReserveVault,
        hlpSrlpAccount: hedge.hlpSrlpAccount, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount, ...yieldAccounts,
        ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, keeperPaymentAccount,
        referralPartner: action === 1 ? null : referralPartner, referralAccrual: action === 1 ? null : referralAccrual, keeper: keeper.publicKey,
      };
      svm.expireBlockhash();
      const tx = await new DuskProtectionOrders(createLeverageDelegateProgram({ provider: program.provider }))
        .executeTransaction({ lpAmount: action === 1 ? 20_000 : 200_000, paymentAmount: maxPay }, executeAccounts as any);
      tx.feePayer = keeper.publicKey;
      const budget = new ComputeBudget(); budget.computeUnitLimit = 1_400_000n; svm.withComputeBudget(budget);
      try {
        const measured = await connection.sendTransactionMeasured(tx, [keeper]);
        const names = cpiEvents(measured.transaction).map((event) => event.name);
        expect(names.indexOf("hlpRebalanced") >= 0 && names.indexOf("hlpClosed") > names.indexOf("hlpRebalanced"), names.join(",")).to.equal(true);
      } finally {
        const standard = new ComputeBudget(); standard.computeUnitLimit = LITESVM_COMPUTE_UNIT_LIMIT; svm.withComputeBudget(standard);
      }
    });
  }

  for (const residual of [false, true]) it(residual
    ? "redeems srLP for protection beside a pending residual"
    : "settles capped protection that improves health short of the target", async function () {
    const f = residual ? await addBalancedLiquidity(228, recenterBucketConfig(), {
      baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1, baseMint: 900_000_000, quoteMint: 900_000_000,
    }) : await addBalancedLiquidity(219);
    if (residual) await openQuoteHedge(f, 20_000_000);
    const { borrowPosition } = await protectionBorrow(f);
    const { order, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount, yieldAccounts } =
      await srlpProtectionOrder(f, borrowPosition, new BN(residual ? 529 : 500), { lpAmount: 3_000, maxLpPerExecution: 1_500, maxPaymentPerExecution: 1_000 });
    const keeper = Keypair.generate();
    await connection.requestAirdrop(keeper.publicKey, LAMPORTS_PER_SOL);
    const keeperPaymentAccount = await createAccount(connection as any, payer, f.quoteMint, keeper.publicKey);
    await mintTo(connection as any, payer, f.quoteMint, keeperPaymentAccount, payer, 100_000);
    const executeAccounts = { protocolFee: { feeRecipient: await orderFeeRecipient(f.quoteMint) }, order, market: f.market,
      futarchyAuthority, borrowPosition, leveragePosition: null, positionOwner: payer.publicKey, baseMint: f.baseMint,
      quoteMint: f.quoteMint, lpMint: f.srlpMint, srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault,
      quoteReserveVault: f.quoteReserveVault, paymentVault: f.quoteReserveVault,
      hlpSrlpAccount: null, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount,
      ...yieldAccounts, ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, keeperPaymentAccount,
      referralPartner: null, referralAccrual: null, keeper: keeper.publicKey,
    };
    const protection = new DuskProtectionOrders(createLeverageDelegateProgram({ provider: program.provider }));
    const execute = async (lpAmount: number, paymentAmount: number) => {
      svm.expireBlockhash();
      const tx = new Transaction().add(await protection.executeInstruction({ lpAmount, paymentAmount }, executeAccounts));
      tx.feePayer = keeper.publicKey;
      const signature = await connection.sendTransaction(tx, [keeper]);
      return { tx, signature };
    };
    const remainingLp = () => (new anchor.BorshAccountsCoder(leverageDelegateIdl)
      .decode("ProtectionOrder", Buffer.from(svm.getAccount(order)!.data)) as any).remaining_lp.toNumber();

    if (residual) await leaveVaultResidual(f);
    // Short of both allowances, an execution below the target still reverts.
    const marketBefore = Buffer.from(svm.getAccount(f.market)!.data);
    const positionBefore = Buffer.from(svm.getAccount(borrowPosition)!.data);
    await rejectsWith(() => execute(1_000, 999), "InvalidOrder");
    expect(Buffer.from(svm.getAccount(borrowPosition)!.data).equals(positionBefore)).to.equal(true);
    expect(remainingLp()).to.equal(3_000);
    expect(Buffer.from(svm.getAccount(f.market)!.data).equals(marketBefore)).to.equal(true);

    // The whole payment allowance, the whole LP allowance, and then the rest
    // of the budget each settle while improving health short of the target.
    for (const [lpAmount, paymentAmount, remaining] of [[1_000, 1_000, 2_000], [1_500, 600, 500], [500, 300, 0]]) {
      const { signature, tx } = await execute(lpAmount, paymentAmount);
      const meta = svm.getTransaction(Buffer.from(signature, "base64")) as any;
      const event = [...new anchor.EventParser(LEVERAGE_DELEGATE_PROGRAM_ID, new anchor.BorshCoder(leverageDelegateIdl))
        .parseLogs(meta.logs())].find((parsed) => parsed.name === "ProtectionExecuted")!.data as any;
      const before = BigInt(event.health_before_bps.toString());
      const after = BigInt(event.health_after_bps.toString());
      expect(after > before, `${lpAmount}/${paymentAmount} improves health`).to.equal(true);
      expect(after < 1_000_001n, `${lpAmount}/${paymentAmount} stops short of the target`).to.equal(true);
      expect(remainingLp()).to.equal(remaining);
      if (residual && remaining === 2_000) {
        // The first successful protection redemption must exercise the hLP
        // prefix and rebuild before the srLP move. No intervening swap.
        const events = cpiEvents(tx).map(e => e.name);
        expect(events).not.to.include("swapExecuted");
        expect(events).to.include("hlpRebalanced");
        checkRebuilt(f);
      }
    }
  });

  it("closes a cancelled protection order once its yield is harvested", async function () {
    const f = await addBalancedLiquidity(221);
    const { borrowPosition } = await protectionBorrow(f);
    const { order, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount, yieldAccounts, cancel } =
      await srlpProtectionOrder(f, borrowPosition, new BN(501), { lpAmount: 12_000, maxLpPerExecution: 10_000, maxPaymentPerExecution: 10_000 });
    // Swap fees accrue to the escrowed srLP.
    await swapBaseForQuote(f, [], 20_000, 1);
    const protection = new DuskProtectionOrders(createLeverageDelegateProgram({ provider: program.provider }));
    const closeAccounts = { order, custodyLpAccount, ...yieldAccounts, baseMint: f.baseMint, quoteMint: f.quoteMint,
      custodyBaseAccount, custodyQuoteAccount, ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount,
      owner: payer.publicKey };
    const close = async (signer = payer, accounts = closeAccounts) => {
      const tx = new Transaction().add(await protection.closeInstruction(accounts));
      tx.feePayer = signer.publicKey;
      return connection.sendTransaction(tx, [signer]);
    };

    await rejectsWith(() => close(), "InvalidOrder");
    await cancel();
    // Cancellation checkpointed the order's swap-fee share.
    const decodeYield = (address: PublicKey) => accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(address)!.data)) as any;
    expect(decodeYield(yieldAccounts.baseYieldAccount).accrued_swap_fee_amount.toNumber() > 0).to.equal(true);
    await rejectsWith(() => close(), "UnclaimedYield");
    const stranger = Keypair.generate();
    await connection.requestAirdrop(stranger.publicKey, LAMPORTS_PER_SOL);
    await rejectsWith(() => close(stranger, { ...closeAccounts, owner: stranger.publicKey }), "ConstraintSeeds");

    for (const [assetMint, reserveVault, recipientAssetAccount, yieldAccount] of [
      [f.baseMint, f.baseReserveVault, f.ownerBaseAccount, yieldAccounts.baseYieldAccount],
      [f.quoteMint, f.quoteReserveVault, f.ownerQuoteAccount, yieldAccounts.quoteYieldAccount],
    ]) {
      const state = decodeYield(yieldAccount);
      if (state.accrued_swap_fee_amount.isZero() && state.accrued_interest_amount.isZero()) continue;
      svm.expireBlockhash();
      await connection.sendTransaction(await program.methods.harvest({ tokenKind: { srlp: {} } }).accounts({
        market: f.market, owner: order, caller: payer.publicKey, assetMint, lpMint: f.srlpMint, ownerLpAccount: custodyLpAccount,
        reserveVault, recipientAssetAccount, yieldAccount, tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
      }).transaction(), [payer]);
    }

    // LP transferred into custody after cancellation blocks the close until
    // cancellation runs again and refunds it.
    svm.expireBlockhash();
    await connection.sendTransaction(new Transaction().add(await createTransferCheckedWithTransferHookInstruction(
      connection as any, f.ownerSrlpAccount, f.srlpMint, custodyLpAccount, payer.publicKey, 1n, 6, [], undefined, TOKEN_2022_PROGRAM_ID
    )), [payer]);
    await rejectsWith(() => close(), "InvalidTokenAccount");
    await cancel();

    // An asset balance left in custody goes to the sponsor before the account closes.
    await mintTo(connection as any, payer, f.baseMint, custodyBaseAccount, payer, 7);
    const closed = [order, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount];
    const rent = closed.reduce((total, address) => total + BigInt(svm.getAccount(address)!.lamports), 0n);
    const lamportsBefore = BigInt(svm.getAccount(payer.publicKey)!.lamports);
    const baseBefore = (await getAccount(connection as any, f.ownerBaseAccount)).amount;
    svm.expireBlockhash();
    await close();
    for (const address of closed) expect(svm.getAccount(address)).to.equal(null);
    expect((await getAccount(connection as any, f.ownerBaseAccount)).amount - baseBefore).to.equal(7n);
    expect(BigInt(svm.getAccount(payer.publicKey)!.lamports) - lamportsBefore).to.equal(rent - 5_000n);
    // Dusk keeps the yield accounts; they still name the sponsor as recipient.
    expect(decodeYield(yieldAccounts.baseYieldAccount).recipient.equals(payer.publicKey)).to.equal(true);
    expect(svm.getAccount(yieldAccounts.quoteYieldAccount)).to.not.equal(null);
  });

  // The third market has META/USDC's decimals and a price near its own; the
  // last is oracle-guided, priced by its report at 3.
  for (const { label, seed, withHlp, decimals: mintDecimals, baseUnit, quoteUnit, guided, pendingResidual } of [
    { label: "", seed: 223, withHlp: false, decimals: { base: 6, quote: 6 }, baseUnit: 1_000_000, quoteUnit: 2_000_000 },
    { label: " (pending residual)", pendingResidual: true, seed: 225, withHlp: true, decimals: { base: 6, quote: 6 }, baseUnit: 1_000_000, quoteUnit: 2_000_000 },
    { label: " (hLP market)", seed: 224, withHlp: true, decimals: { base: 6, quote: 6 }, baseUnit: 1_000_000, quoteUnit: 2_000_000 },
    { label: " (hLP market, 9 and 6 decimals)", seed: 226, withHlp: true, decimals: { base: 9, quote: 6 }, baseUnit: 1_000_000_000, quoteUnit: 2_900_000 },
    { label: " (oracle-guided hLP market)", seed: 227, withHlp: true, decimals: { base: 6, quote: 6 }, baseUnit: 1_000_000, quoteUnit: 3_000_000, guided: true },
  ]) it(pendingResidual ? "reinvests a fee order beside a pending residual" : `runs a fee order: reinvests, then converts the owner's swap fees by their rule, and cancels${label}`, async function () {
    const oracle = guided ? normalizedTestOracle() : undefined;
    const f = await addBalancedLiquidity(seed, pendingResidual ? recenterBucketConfig() : marketConfig(), {
      baseDeposit: 100 * baseUnit, quoteDeposit: 100 * quoteUnit, minSrlp: 1, baseMint: 500 * baseUnit, quoteMint: 500 * quoteUnit,
    }, mintDecimals, TOKEN_PROGRAM_ID, undefined, oracle ? async fixture => oracle.publish(fixture) : undefined, oracle?.policy ?? null);
    // An oracle report lasts 100 slots: every step forward publishes a fresh one.
    let oracleSequence = 1n;
    const advance = (slots: bigint) => {
      svm.warpToSlot(svm.getClock().slot + slots);
      if (oracle) oracle.publish(f, ++oracleSequence);
    };
    const oracleMetas = oracle ? oracle.metas : [];
    await initializeLpTransferHook(f, f.srlpMint);
    // With hLP capital in the pool, every swap carries the hLP accounts.
    if (withHlp) await openBaseHedge(f, 10 * baseUnit, undefined, oracleMetas);
    if (pendingResidual) await openQuoteHedge(f, 10 * quoteUnit);
    const hlpAccounts = withHlp ? hlpSwapAccounts(f) : [];
    // A swap takes the hLP accounts first and finds the oracle accounts by key.
    const swapAccounts = [...hlpAccounts, ...oracleMetas];
    const order = PublicKey.findProgramAddressSync([Buffer.from("fee_order"), f.market.toBuffer(), payer.publicKey.toBuffer()],
      LEVERAGE_DELEGATE_PROGRAM_ID)[0];
    const classicAta = async (mint: PublicKey, owner: PublicKey) => {
      const ata = getAssociatedTokenAddressSync(mint, owner, true, TOKEN_PROGRAM_ID);
      svm.expireBlockhash();
      await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(
        payer.publicKey, ata, owner, mint, TOKEN_PROGRAM_ID)), [payer]);
      return ata;
    };
    const balance = async (account: PublicKey, program = TOKEN_PROGRAM_ID) =>
      (await getAccount(connection as any, account, undefined, program)).amount;
    const decodeYield = (address: PublicKey) => accountCoder.decode("YieldAccount", Buffer.from(svm.getAccount(address)!.data)) as any;
    // The owner's client sets the order up: its token and yield accounts,
    // then the owner's fee recipient pointed at it.
    const agentBase = await classicAta(f.baseMint, order);
    const agentQuote = await classicAta(f.quoteMint, order);
    const agentSrlp = await createToken2022Ata(f.srlpMint, order);
    const agentYield = await initializeYieldAccounts(f, order, f.srlpMint, "srlp");
    const ownerYield = {
      base: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.baseMint, "srlp")[0],
      quote: deriveYieldAccountAddress(f.market, payer.publicKey, f.srlpMint, f.quoteMint, "srlp")[0],
    };
    const setRecipient = async (recipient: PublicKey) => {
      for (const [assetMint, yieldAccount] of [[f.baseMint, ownerYield.base], [f.quoteMint, ownerYield.quote]]) {
        svm.expireBlockhash();
        await connection.sendTransaction(await program.methods.setYieldRecipient({ tokenKind: { srlp: {} }, recipient }).accounts({
          market: f.market, owner: payer.publicKey, assetMint, lpMint: f.srlpMint, yieldAccount,
          eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
        }).transaction(), [payer]);
      }
    };
    const rule = (overrides: Record<string, unknown> = {}) => ({
      action: 1, minClaimQuote: new BN(1), minIntervalSlots: new BN(100), minPriceE18: new BN(0), maxPriceE18: new BN(0),
      maxSpotEmaGapBps: 1_000, slippageBps: 500, keeperFeeBps: 50, expiresAt: new BN(0), ...overrides,
    });
    const createAccounts = {
      owner: payer.publicKey, market: f.market, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint, order,
      agentBaseAccount: agentBase, agentQuoteAccount: agentQuote, agentSrlpAccount: agentSrlp,
      ownerBaseYieldAccount: ownerYield.base, ownerQuoteYieldAccount: ownerYield.quote,
      agentBaseYieldAccount: agentYield.baseYieldAccount, agentQuoteYieldAccount: agentYield.quoteYieldAccount,
      systemProgram: SystemProgram.programId,
    };
    // Creating the order needs the recipient already pointed at it.
    await rejectsWith(async () => connection.sendTransaction(await leverageDelegateProgram.methods.createFeeOrder(rule())
      .accounts(createAccounts).transaction(), [payer]), "FeeOrderNotRecipient");
    await setRecipient(order);
    svm.expireBlockhash();
    await connection.sendTransaction(await leverageDelegateProgram.methods.createFeeOrder(rule()).accounts(createAccounts).transaction(), [payer]);

    const executor = Keypair.generate();
    await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
    const executorBase = await classicAta(f.baseMint, executor.publicKey);
    const executorQuote = await classicAta(f.quoteMint, executor.publicKey);
    const treasuryBase = await orderFeeRecipient(f.baseMint);
    const treasuryQuote = await orderFeeRecipient(f.quoteMint);
    const hook = buildLpTransferHookAccountMetas({ lpMint: f.srlpMint, market: f.market, sourceOwner: order,
      destinationOwner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint, tokenKind: "srlp" });
    let transactionBytes = 0;
    // A keeper keeps one lookup table for each market's shared accounts; an
    // order's own accounts stay in the transaction.
    const ownAccounts = new Set([order, agentBase, agentQuote, agentSrlp, agentYield.baseYieldAccount, agentYield.quoteYieldAccount,
      payer.publicKey, f.ownerBaseAccount, f.ownerQuoteAccount, f.ownerSrlpAccount, ownerYield.base, ownerYield.quote,
      executor.publicKey, executorBase, executorQuote].map(key => key.toBase58()));
    const shared = [futarchyAuthority, f.market, f.baseMint, f.quoteMint, f.srlpMint, f.baseReserveVault, f.quoteReserveVault,
      treasuryBase, treasuryQuote, eventAuthority(), SYSVAR_INSTRUCTIONS_PUBKEY, DUSK_PROGRAM_ID, TOKEN_PROGRAM_ID,
      TOKEN_2022_PROGRAM_ID, SystemProgram.programId, ComputeBudgetProgram.programId, LEVERAGE_DELEGATE_PROGRAM_ID,
      ...[...swapAccounts, ...hook].map(meta => meta.pubkey)].filter(key => !ownAccounts.has(key.toBase58()));
    const slotHash = svm.getSlotHashes()[0];
    slotHash.slot = svm.getClock().slot; slotHash.hash = (await connection.getLatestBlockhash()).blockhash;
    svm.setSlotHashes([slotHash]);
    const plan = marketCreationLookupTablePlan({ payer: payer.publicKey, recentSlot: Number(slotHash.slot),
      initializeMarketInstruction: new TransactionInstruction({ programId: DUSK_PROGRAM_ID, data: Buffer.alloc(0),
        keys: shared.map(pubkey => ({ pubkey, isWritable: false, isSigner: false })) }) });
    await connection.sendTransaction(new Transaction().add(plan.createInstruction), [payer]);
    for (const ix of plan.extendInstructions) await connection.sendTransaction(new Transaction().add(ix), [payer]);
    advance(1n);
    const lookup = new AddressLookupTableAccount({ key: plan.address,
      state: AddressLookupTableAccount.deserialize(svm.getAccount(plan.address)!.data) });
    // An order runs only before the curve changes in its slot: each execution
    // starts a new one unless the test means to share the slot.
    let receiptChecks = 0;
    const execute = async (sameSlot = false, omitHlp = false) => {
      if (!sameSlot) advance(1n);
      svm.expireBlockhash();
      const tx = await leverageDelegateProgram.methods.executeFeeOrder({
        swapAccountCount: omitHlp ? 0 : hlpAccounts.length, oracleAccountCount: oracleMetas.length,
      }).accounts({
        order, market: f.market, futarchyAuthority, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
        baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault, owner: payer.publicKey,
        ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
        ownerBaseYieldAccount: ownerYield.base, ownerQuoteYieldAccount: ownerYield.quote,
        agentBaseAccount: agentBase, agentQuoteAccount: agentQuote, agentSrlpAccount: agentSrlp,
        agentBaseYieldAccount: agentYield.baseYieldAccount, agentQuoteYieldAccount: agentYield.quoteYieldAccount,
        executor: executor.publicKey, executorBaseAccount: executorBase, executorQuoteAccount: executorQuote,
        treasuryBaseAccount: treasuryBase, treasuryQuoteAccount: treasuryQuote, duskEventAuthority: eventAuthority(),
        instructionsSysvar: SYSVAR_INSTRUCTIONS_PUBKEY, duskProgram: DUSK_PROGRAM_ID, tokenProgram: TOKEN_PROGRAM_ID,
        token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      }).remainingAccounts([...(omitHlp ? oracleMetas : swapAccounts), ...hook]).transaction();
      // Like protection orders, an execution allocates past the default heap.
      const v0 = new VersionedTransaction(new TransactionMessage({ payerKey: executor.publicKey,
        recentBlockhash: (await connection.getLatestBlockhash()).blockhash,
        instructions: [ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }), ...tx.instructions] }).compileToV0Message([lookup]));
      v0.sign([executor]);
      transactionBytes = v0.serialize().length;
      expect(transactionBytes).to.be.at.most(1_232);
      // The split applies to each agent balance after harvest, including
      // tokens already held. Check each classic SPL recipient independently.
      const recipients = [
        [f.baseMint, agentBase, executorBase, treasuryBase],
        [f.quoteMint, agentQuote, executorQuote, treasuryQuote],
      ] as const;
      const before = await Promise.all(recipients.map(async ([mint, agent, keeper, treasury]) => ({
        mint, keeper, treasury, held: await balance(agent),
        keeperBefore: await balance(keeper), treasuryBefore: await balance(treasury),
      })));
      const measurement = await connection.sendTransactionMeasured(v0, []);
      const claims = cpiEvents(v0).filter(event => event.name === "yieldClaimed");
      for (const claim of claims) {
        expect(claim.data.recipient.equals(order)).to.equal(true);
        expect(recipients.some(([mint]) => claim.data.assetMint.equals(mint))).to.equal(true);
      }
      for (const row of before) {
        const credits = claims.filter(event => event.data.assetMint.equals(row.mint));
        expect(credits.length).to.be.at.most(1);
        const received = credits.length ? BigInt(credits[0].data.recipientCredit.toString()) : 0n;
        const gross = row.held + received;
        const tip = gross / 200n; // 50 bps in this order
        const fee = (gross + 999n) / 1_000n; // 10 bps rounded up
        const protocol = fee > gross - tip ? gross - tip : fee;
        expect(await balance(row.keeper) - row.keeperBefore).to.equal(tip);
        expect(await balance(row.treasury) - row.treasuryBefore).to.equal(protocol);
        receiptChecks += 1;
      }
      return measurement;
    };
    const update = async (overrides: Record<string, unknown>) => {
      svm.expireBlockhash();
      await connection.sendTransaction(await leverageDelegateProgram.methods.updateFeeOrder(rule(overrides))
        .accounts({ owner: payer.publicKey, order }).transaction(), [payer]);
    };
    const agentEmpty = async () => {
      expect(await balance(agentBase)).to.equal(0n);
      expect(await balance(agentQuote)).to.equal(0n);
      expect(await balance(agentSrlp, TOKEN_2022_PROGRAM_ID)).to.equal(0n);
    };

    // Fees in both tokens; the order reinvests them as the owner's srLP.
    await swapBaseForQuote(f, swapAccounts, baseUnit, 1);
    await swapQuoteForBase(f, swapAccounts, quoteUnit, 1);
    if (pendingResidual) {
      await leaveVaultResidual(f);
      // Stage balanced post-fee balances. A preceding swap would itself clear
      // the residual and leave the delegate's deposit prefix untested.
      const market = accountCoder.decode("Market", Buffer.from(svm.getAccount(f.market)!.data)) as any;
      const reserve = (side: any) => {
        const l = side.fees.ledger;
        return BigInt(side.reserves.live_reserve.add(l.funding_recognized).add(l.deficit)
          .sub(l.credited).sub(l.protocol_unpaid).toString());
      };
      const fund = new Transaction();
      for (const [side, yieldKey, source, mint, recipient] of [
        [market.base_side, ownerYield.base, f.ownerBaseAccount, f.baseMint, agentBase],
        [market.quote_side, ownerYield.quote, f.ownerQuoteAccount, f.quoteMint, agentQuote],
      ] as const) {
        const target = reserve(side) / 5n;
        const accrued = BigInt(decodeYield(yieldKey).accrued_swap_fee_amount.toString());
        const net = (n: bigint) => n - n / 200n - (n + 999n) / 1_000n;
        let amount = target;
        while (net(amount) < target) amount += target - net(amount);
        expect(net(amount)).to.equal(target);
        expect(amount > accrued).to.equal(true);
        fund.add(createTransferCheckedInstruction(source, mint, recipient, payer.publicKey, amount - accrued, 6));
      }
      await connection.sendTransaction(fund, [payer]);
      // The protected bucket costs more than this order's 5% limit.
      // Both failed attempts must leave the curve and the owner's funds intact.
      const tracked = [f.market, order, agentBase, agentQuote, ownerYield.base, ownerYield.quote, f.ownerSrlpAccount];
      const snapshot = () => tracked.map(key => Buffer.from(svm.getAccount(key)!.data));
      const before = snapshot();
      await rejectsWith(() => execute(false, true), "HlpRebuildAccountsRequired");
      expect(snapshot()).to.deep.equal(before);
      await rejectsWith(() => execute(), "SlippageExceeded");
      expect(snapshot()).to.deep.equal(before);
      await update({ slippageBps: 900 });
    }
    const srlpBefore = await balance(f.ownerSrlpAccount, TOKEN_2022_PROGRAM_ID);
    const reinvested = await execute();
    console.log(`    fee order reinvest${label}: ${reinvested.computeUnits.toLocaleString()} CU, ${transactionBytes} bytes`);
    expect(await balance(f.ownerSrlpAccount, TOKEN_2022_PROGRAM_ID) > srlpBefore).to.equal(true);
    await agentEmpty();
    // Reinvestment can now include its own balancing swap. The harvest
    // precedes it, so the owner can accrue a share of that swap's fees.
    // The original balances must be gone on both sides.
    const swaps = cpiEvents(reinvested.transaction).filter(e => e.name === "swapExecuted");
    for (const [index, account] of [ownerYield.base, ownerYield.quote].entries()) {
      const earned = swaps.filter(e => e.data.assetInSide === index).reduce((sum, e) =>
        sum + BigInt(e.data.baseFee.toString()) + BigInt(e.data.volatilityFee.toString())
          + BigInt(e.data.divergenceFee.toString()) - BigInt(e.data.retainedFee.toString()), 0n);
      const outstanding = BigInt(decodeYield(account).accrued_swap_fee_amount.toString());
      expect(outstanding <= earned, `balance after reinvestment ${outstanding} exceeds new fees ${earned}`).to.equal(true);
    }
    expect(await balance(executorBase) + await balance(executorQuote) > 0n).to.equal(true);
    expect(await balance(treasuryBase) + await balance(treasuryQuote) > 0n).to.equal(true);
    if (pendingResidual) {
      const events = cpiEvents(reinvested.transaction).map(e => e.name);
      expect(events).not.to.include("swapExecuted");
      expect(events).to.include("hlpRebalanced");
      checkRebuilt(f);
      expect(receiptChecks).to.equal(2);
      console.log("FV_PAYOUT", seed, receiptChecks);
      return;
    }
    // The rule's interval holds the next execution back.
    await swapBaseForQuote(f, swapAccounts, baseUnit, 1);
    await rejectsWith(() => execute(), "FeeOrderNotDue");

    // Converted to quote: the owner receives quote and keeps no base fee.
    advance(101n);
    await update({ action: 3 });
    const [baseBefore, quoteBefore] = [await balance(f.ownerBaseAccount), await balance(f.ownerQuoteAccount)];
    const converted = await execute();
    console.log(`    fee order convert${label}: ${converted.computeUnits.toLocaleString()} CU`);
    expect(await balance(f.ownerQuoteAccount) > quoteBefore).to.equal(true);
    expect(await balance(f.ownerBaseAccount)).to.equal(baseBefore);
    await agentEmpty();
    // A trade earlier in the same slot holds the order back, so a push towards
    // a lagging EMA cannot be followed by a fill at its stale price.
    advance(101n);
    await swapBaseForQuote(f, swapAccounts, baseUnit, 1);
    await rejectsWith(() => execute(true), "FeeOrderCurveMovedThisSlot");

    // Outside the owner's price band, or below their minimum, nothing runs.
    advance(101n);
    await swapQuoteForBase(f, swapAccounts, quoteUnit, 1);
    await update({ action: 3, maxPriceE18: new BN(1) });
    await rejectsWith(() => execute(), "FeeOrderPriceOutOfBand");
    await update({ action: 3, minClaimQuote: new BN("1000000000000") });
    await rejectsWith(() => execute(), "FeeOrderBelowMinimum");
    // Back inside the rule, the same claim converts.
    await update({ action: 3 });
    const quoteBeforeRetry = await balance(f.ownerQuoteAccount);
    await execute();
    expect(await balance(f.ownerQuoteAccount) > quoteBeforeRetry).to.equal(true);
    await agentEmpty();
    // A few atoms, claimed or sent to the order by anyone, never block it:
    // too little to swap, they go to the owner as they are.
    // Base atoms are scaled so the sweep crosses the swap threshold at any decimals.
    const baseScale = 10 ** (mintDecimals.base - mintDecimals.quote) * (mintDecimals.base > mintDecimals.quote ? 1_000 : 1);
    for (const [action, mint, from, to, scale, decimals] of [
      [3, f.baseMint, f.ownerBaseAccount, agentBase, baseScale, mintDecimals.base],
      [2, f.quoteMint, f.ownerQuoteAccount, agentQuote, 1, mintDecimals.quote],
      [1, f.baseMint, f.ownerBaseAccount, agentBase, baseScale, mintDecimals.base]] as const) {
      await update({ action, minIntervalSlots: new BN(0) });
      for (const atoms of [1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377, 610]) {
        svm.expireBlockhash();
        await connection.sendTransaction(new Transaction().add(createTransferCheckedInstruction(
          from, mint, to, payer.publicKey, atoms * scale, decimals)), [payer]);
        await execute();
        await agentEmpty();
      }
    }

    expect(receiptChecks).to.equal(90); // 3 regular and 42 small executions, each with two assets
    console.log("FV_PAYOUT", seed, receiptChecks);
    // The owner stops the order from Dusk alone: it then claims nothing.
    advance(101n);
    await setRecipient(payer.publicKey);
    await rejectsWith(() => execute(), "FeeOrderNotRecipient");

    // Cancelling closes the order and its accounts; the recipient stays the owner.
    await setRecipient(order);
    const closed = [order, agentBase, agentQuote, agentSrlp];
    svm.expireBlockhash();
    await connection.sendTransaction(await leverageDelegateProgram.methods.cancelFeeOrder().accounts({
      owner: payer.publicKey, order, market: f.market, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
      agentBaseAccount: agentBase, agentQuoteAccount: agentQuote, agentSrlpAccount: agentSrlp,
      ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, ownerSrlpAccount: f.ownerSrlpAccount,
      ownerBaseYieldAccount: ownerYield.base, ownerQuoteYieldAccount: ownerYield.quote, duskEventAuthority: eventAuthority(),
      duskProgram: DUSK_PROGRAM_ID, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
    }).remainingAccounts(hook).transaction(), [payer]);
    for (const address of closed) expect(svm.getAccount(address)).to.equal(null);
    for (const account of [ownerYield.base, ownerYield.quote]) expect(decodeYield(account).recipient.equals(payer.publicKey)).to.equal(true);
  });

  it("builds fee orders with the SDK: opens one, executes it through a lookup table, and cancels it", async function () {
    const f = await addBalancedLiquidity(225, marketConfig(), {
      baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1, baseMint: 500_000_000, quoteMint: 500_000_000,
    });
    await initializeLpTransferHook(f, f.srlpMint);
    await openBaseHedge(f, 10_000_000);
    const sdk = new DuskFeeOrders(createLeverageDelegateProgram({ provider: program.provider }));
    const order = deriveFeeOrderAddress(f.market, payer.publicKey)[0];
    const opening = await sdk.createInstructions(f.market, payer.publicKey, {
      action: FEE_ORDER_ACTION.convertToQuote, minClaimQuote: 1, minIntervalSlots: 0,
      maxSpotEmaGapBps: 1_000, slippageBps: 500, keeperFeeBps: 50,
    });
    for (const part of [opening.slice(0, 4), opening.slice(4)]) {
      svm.expireBlockhash();
      await connection.sendTransaction(new Transaction().add(...part), [payer]);
    }
    await swapBaseForQuote(f, hlpSwapAccounts(f), 1_000_000, 1);
    const executor = Keypair.generate();
    await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
    for (const mint of [f.baseMint, f.quoteMint]) {
      await orderFeeRecipient(mint);
      await connection.sendTransaction(new Transaction().add(createAssociatedTokenAccountIdempotentInstruction(payer.publicKey,
        getAssociatedTokenAddressSync(mint, executor.publicKey), executor.publicKey, mint)), [payer]);
    }
    const slotHash = svm.getSlotHashes()[0];
    slotHash.slot = svm.getClock().slot; slotHash.hash = (await connection.getLatestBlockhash()).blockhash;
    svm.setSlotHashes([slotHash]);
    const plan = feeOrderLookupTablePlan({ payer: payer.publicKey, recentSlot: Number(slotHash.slot),
      executeInstruction: await sdk.executeInstruction(order, executor.publicKey) });
    await connection.sendTransaction(new Transaction().add(plan.createInstruction), [payer]);
    for (const ix of plan.extendInstructions) await connection.sendTransaction(new Transaction().add(ix), [payer]);
    svm.warpToSlot(svm.getClock().slot + 1n);
    svm.expireBlockhash();
    const lookup = new AddressLookupTableAccount({ key: plan.address,
      state: AddressLookupTableAccount.deserialize(svm.getAccount(plan.address)!.data) });
    const quoteBefore = (await getAccount(connection as any, f.ownerQuoteAccount)).amount;
    const tx = await sdk.executeVersionedTransaction(order, executor.publicKey,
      { recentBlockhash: (await connection.getLatestBlockhash()).blockhash, lookupTables: [lookup] });
    tx.sign([executor]);
    await connection.sendTransaction(tx);
    expect((await getAccount(connection as any, f.ownerQuoteAccount)).amount > quoteBefore).to.equal(true);
    svm.expireBlockhash();
    await connection.sendTransaction(new Transaction().add(await sdk.cancelInstruction(f.market, payer.publicKey)), [payer]);
    expect(svm.getAccount(order)).to.equal(null);
  });

  it("fails hLP orders on a retired cohort before funds move and still cancels them", async function () {
    const f = await addBalancedLiquidity(127, marketConfig(), {
      baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1,
      baseMint: 500_000_000, quoteMint: 500_000_000,
    });
    const hedge = await openBaseHedge(f, 10_000_000);
    await initializeLpTransferHook(f, f.baseHlpMint);
    const hookAccounts = (sourceOwner: PublicKey, destinationOwner: PublicKey) => buildLpTransferHookAccountMetas({
      lpMint: f.baseHlpMint, market: f.market, sourceOwner, destinationOwner, baseMint: f.baseMint, quoteMint: f.quoteMint, tokenKind: "hlp",
    });
    const hlpBalance = async () => (await getAccount(connection as any, hedge.ownerBaseHlpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount;
    const ownerHlpBefore = await hlpBalance();

    // A base-hLP stop order.
    const hlpOrderId = new BN(910);
    const hlpOrder = PublicKey.findProgramAddressSync([Buffer.from("hlp_order"), f.market.toBuffer(), payer.publicKey.toBuffer(),
      f.baseHlpMint.toBuffer(), hlpOrderId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
    const hlpCustody = await createToken2022Ata(f.baseHlpMint, hlpOrder);
    const hlpYield = await initializeYieldAccounts(f, hlpOrder, f.baseHlpMint, "hlp");
    await connection.sendTransaction(await leverageDelegateProgram.methods.createHlpOrder({
      orderId: hlpOrderId, kind: 1, hlpAmount: new BN(1_000_000), triggerNad: new BN(100_000_000_000), minTargetAmountOut: new BN(1),
    }).accounts({ market: f.market, targetHlpMint: f.baseHlpMint, baseMint: f.baseMint, quoteMint: f.quoteMint, order: hlpOrder,
      ownerHlpAccount: hedge.ownerBaseHlpAccount, custodyHlpAccount: hlpCustody, ...hlpYield, owner: payer.publicKey,
      duskEventAuthority: eventAuthority(), duskProgram: DUSK_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId,
    }).remainingAccounts(hookAccounts(payer.publicKey, hlpOrder)).transaction(), [payer]);

    // A base-hLP protection order that repays a base borrow. Closing the vault
    // below rewrites the quote borrow index, which public quote debt would
    // fail Dusk's reserve invariant on, so this position borrows base.
    const positionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(f.market, payer.publicKey, positionId)[0];
    await connection.sendTransaction(await program.methods.depositCollateral({ positionId, depositAmount: new BN(20_000) }).accounts({
      market: f.market, owner: payer.publicKey, assetMint: f.quoteMint, collateralVault: f.quoteCollateralVault,
      ownerAssetAccount: f.ownerQuoteAccount, borrowPosition, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      systemProgram: SystemProgram.programId, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    await connection.sendTransaction(await program.methods.borrow({ borrowAmount: new BN(5_000), minDebtAmountOut: new BN(5_000),
      minLiquidationCfBps: 0, referrer: null }).accounts({
      market: f.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: f.baseMint, collateralAssetMint: f.quoteMint,
      reserveVault: f.baseReserveVault, ownerDebtAccount: f.ownerBaseAccount, borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    const protectionId = new BN(510);
    const protectionOrder = PublicKey.findProgramAddressSync([Buffer.from("protection_order"), payer.publicKey.toBuffer(),
      protectionId.toArrayLike(Buffer, "le", 8)], LEVERAGE_DELEGATE_PROGRAM_ID)[0];
    const custodyLpAccount = await createToken2022Ata(f.baseHlpMint, protectionOrder);
    const custodyBaseAccount = await createAccount(connection as any, payer, f.baseMint, protectionOrder, Keypair.generate());
    const custodyQuoteAccount = await createAccount(connection as any, payer, f.quoteMint, protectionOrder, Keypair.generate());
    const protectionYield = await initializeYieldAccounts(f, protectionOrder, f.baseHlpMint, "hlp");
    await connection.sendTransaction(await leverageDelegateProgram.methods.createProtectionOrder({
      orderId: protectionId, action: 0, debtAsset: 0, lpAmount: new BN(1_000_000), maxLpPerExecution: new BN(10_000),
      maxPaymentPerExecution: new BN(10_000), triggerHealthBps: new BN(1_000_000), targetHealthBps: new BN(1_000_001),
      minPaymentPerLpNad: new BN(1), keeperFeeBps: 100, expiresAt: new BN(svm.getClock().unixTimestamp.toString()).addn(3_600),
    }).accounts({ market: f.market, borrowPosition, leveragePosition: null, lpMint: f.baseHlpMint, baseMint: f.baseMint,
      quoteMint: f.quoteMint, order: protectionOrder, ownerLpAccount: hedge.ownerBaseHlpAccount, custodyLpAccount,
      ...protectionYield, owner: payer.publicKey, duskEventAuthority: eventAuthority(), duskProgram: DUSK_PROGRAM_ID,
      token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
    }).remainingAccounts(hookAccounts(payer.publicKey, protectionOrder)).transaction(), [payer]);
    expect(ownerHlpBefore - await hlpBalance()).to.equal(2_000_000n);

    // Terminally close the base hLP vault and rotate its cohort, as Dusk's
    // own cohort test does.
    await swapBaseForQuote(f, hlpSwapAccounts(f), 1_000_000, 1);
    const originalAccount = svm.getAccount(f.market)!;
    const terminal = accountCoder.decode("Market", Buffer.from(originalAccount.data)) as any;
    const srlpSupply = BigInt(terminal.base_side.shares.srlp_supply.toString());
    const vaultShares = BigInt(terminal.base_hlp_vault.srlp_shares.toString());
    const targetClaim = BigInt(terminal.base_side.reserves.live_reserve.toString()) * vaultShares / srlpSupply;
    const borrowedClaim = BigInt(terminal.quote_side.reserves.live_reserve.toString()) * vaultShares / srlpSupply;
    const preview = decodePreviewMarketReturnData(await simulateReturnData(
      await program.methods.previewMarket().accounts({ market: f.market }).transaction()
    )) as any;
    const grossClaim = borrowedClaim + targetClaim * BigInt(preview.amm.executableQuoteReserve.toString()) /
      BigInt(preview.amm.executableBaseReserve.toString());
    const desiredDebt = grossClaim + grossClaim / 10n;
    const debtShares = BigInt(terminal.base_hlp_vault.debt_shares.toString());
    terminal.debt.quote_borrow_index_nad = new BN(((desiredDebt * 1_000_000_000n + debtShares - 1n) / debtShares).toString());
    const layout = (accountCoder as any).accountLayouts.get("Market");
    const body = Buffer.alloc(originalAccount.data.length - 8);
    const encoded = layout.layout.encode(terminal, body);
    svm.setAccount(f.market, { ...originalAccount, data: new Uint8Array(Buffer.concat([
      (accountCoder as any).accountDiscriminator("Market"), body.subarray(0, encoded),
    ])) });
    await connection.sendTransaction(await program.methods.closeInsolventHlp({
      targetAsset: 0, maxSocializedLoss: new BN("18446744073709551615"), minCallerBountyOut: new BN(1),
    }).accounts({
      market: f.market, futarchyAuthority, caller: payer.publicKey, borrowedMint: f.quoteMint,
      borrowedReserveVault: f.quoteReserveVault, 
      callerBountyAccount: f.ownerQuoteAccount, srlpMint: f.srlpMint, targetHlpSrlpVault: f.baseHlpSrlpVault,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);
    const freshMint = await createHookedLpMint(f.market);
    await connection.sendTransaction(await program.methods.rotateHlpCohort({
      targetAsset: 0,
    }).accounts({
      payer: payer.publicKey, market: f.market, oldHlpMint: f.baseHlpMint, newHlpMint: freshMint,
      oldTokenMetadata: deriveTokenMetadataAddress(f.baseHlpMint)[0],
      oldCohort: deriveHlpCohortAddress(f.market, f.baseHlpMint)[0],
      newCohort: deriveHlpCohortAddress(f.market, freshMint)[0], newTokenMetadata: deriveTokenMetadataAddress(freshMint)[0],
      sysvarInstructions: SYSVAR_INSTRUCTIONS_PUBKEY, token2022Program: TOKEN_2022_PROGRAM_ID,
      tokenMetadataProgram: TOKEN_METADATA_PROGRAM_ID, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction(), [payer]);

    // Both executions stop at the cohort check, before any transfer.
    const executor = Keypair.generate();
    await connection.requestAirdrop(executor.publicKey, LAMPORTS_PER_SOL);
    const executorTargetAccount = await createAccount(connection as any, payer, f.baseMint, executor.publicKey, Keypair.generate());
    const keeperPaymentAccount = await createAccount(connection as any, payer, f.baseMint, executor.publicKey, Keypair.generate());
    await mintTo(connection as any, payer, f.baseMint, keeperPaymentAccount, payer, 100_000);
    const feeRecipient = await orderFeeRecipient(f.baseMint);
    const hlpCustodyTarget = await createAccount(connection as any, payer, f.baseMint, hlpOrder, Keypair.generate());
    await rejectsWith(async () => connection.sendTransaction(await leverageDelegateProgram.methods.executeHlpOrder({ orderId: hlpOrderId }).accounts({
      order: hlpOrder, market: f.market, futarchyAuthority, baseMint: f.baseMint, quoteMint: f.quoteMint, srlpMint: f.srlpMint,
      targetHlpMint: f.baseHlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
      custodyTargetAccount: hlpCustodyTarget, custodyHlpAccount: hlpCustody,
      hlpSrlpAccount: hedge.hlpSrlpAccount, ...hlpYield, ownerTargetAccount: f.ownerBaseAccount, executorTargetAccount,
      executor: executor.publicKey, orderOwner: payer.publicKey, duskEventAuthority: eventAuthority(), duskProgram: DUSK_PROGRAM_ID,
      protocolFee: { feeRecipient }, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
    }).transaction(), [payer, executor]), "HlpCohortRetired");
    const protection = new DuskProtectionOrders(createLeverageDelegateProgram({ provider: program.provider }));
    await rejectsWith(async () => {
      const tx = new Transaction().add(await protection.executeInstruction({ lpAmount: 10_000, paymentAmount: 1_000 }, {
        protocolFee: { feeRecipient }, order: protectionOrder, market: f.market, futarchyAuthority, borrowPosition,
        leveragePosition: null, positionOwner: payer.publicKey, baseMint: f.baseMint, quoteMint: f.quoteMint,
        lpMint: f.baseHlpMint, srlpMint: f.srlpMint, baseReserveVault: f.baseReserveVault, quoteReserveVault: f.quoteReserveVault,
        paymentVault: f.baseReserveVault, 
        hlpSrlpAccount: hedge.hlpSrlpAccount, custodyLpAccount, custodyBaseAccount, custodyQuoteAccount, ...protectionYield,
        ownerBaseAccount: f.ownerBaseAccount, ownerQuoteAccount: f.ownerQuoteAccount, keeperPaymentAccount,
        referralPartner: null, referralAccrual: null, keeper: executor.publicKey,
      }));
      tx.feePayer = executor.publicKey;
      return connection.sendTransaction(tx, [executor]);
    }, "HlpCohortRetired");
    expect((await getAccount(connection as any, keeperPaymentAccount)).amount).to.equal(100_000n);

    // Cancellation returns the retired hLP to its owner.
    await connection.sendTransaction(await leverageDelegateProgram.methods.cancelHlpOrder({ orderId: hlpOrderId }).accounts({
      order: hlpOrder, targetHlpMint: f.baseHlpMint, custodyHlpAccount: hlpCustody, ownerHlpAccount: hedge.ownerBaseHlpAccount,
      owner: payer.publicKey, token2022Program: TOKEN_2022_PROGRAM_ID,
    }).remainingAccounts(hookAccounts(hlpOrder, payer.publicKey)).transaction(), [payer]);
    await connection.sendTransaction(await leverageDelegateProgram.methods.cancelProtectionOrder().accounts({
      order: protectionOrder, lpMint: f.baseHlpMint, custodyLpAccount, ownerLpAccount: hedge.ownerBaseHlpAccount,
      owner: payer.publicKey, token2022Program: TOKEN_2022_PROGRAM_ID,
    }).remainingAccounts(hookAccounts(protectionOrder, payer.publicKey)).transaction(), [payer]);
    expect(await hlpBalance()).to.equal(ownerHlpBefore);
    expect((await getAccount(connection as any, hlpCustody, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
    expect((await getAccount(connection as any, custodyLpAccount, undefined, TOKEN_2022_PROGRAM_ID)).amount).to.equal(0n);
  });

  it("rejects invalid OP feeds atomically while allowing principal and accrued-interest repayment", async function () {
    const config = marketConfig();
    const oracle=normalizedTestOracle();
    const fixture = await addBalancedLiquidity(198, config, {
      baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1,
      baseMint: 1_000_000_000, quoteMint: 2_000_000_000,
    }, 6, TOKEN_PROGRAM_ID, undefined, async f => {
      return oracle.publish(f);
    }, oracle.policy);
    const sdk = new DuskWrite(createDuskProgram({provider: program.provider}));
    const positionId = Keypair.generate().publicKey;
    const borrowPosition = deriveBorrowPositionAddress(fixture.market, payer.publicKey, positionId)[0];
    const collateral = await program.methods.depositCollateral({positionId, depositAmount: new BN(10_000_000)}).accounts({
      market: fixture.market, owner: payer.publicKey, assetMint: fixture.baseMint,
      collateralVault: fixture.baseCollateralVault, ownerAssetAccount: fixture.ownerBaseAccount, borrowPosition,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID, systemProgram: SystemProgram.programId,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).remainingAccounts(oracle.metas).transaction();
    await connection.sendTransaction(collateral, [payer]);
    const borrow = await program.methods.borrow({borrowAmount: new BN(10_000_000), minDebtAmountOut: new BN(10_000_000),
      minLiquidationCfBps: 0, referrer: null}).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey,
      debtAssetMint: fixture.quoteMint, collateralAssetMint: fixture.baseMint, reserveVault: fixture.quoteReserveVault,
      ownerDebtAccount: fixture.ownerQuoteAccount, borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).remainingAccounts(oracle.metas).transaction();
    await connection.sendTransaction(borrow, [payer]);
    const swap = await sdk.buildSwapInstruction({market: fixture.market, trader: payer.publicKey,
      assetInMint: fixture.baseMint, assetOutMint: fixture.quoteMint, exactAssetIn: 100, minAssetOut: 1});
    const source = svm.getAccount(oracle.key)!;
    const mutations: [string, (data: Buffer) => void][] = [
      ["identity", d => { d[8] ^= 1; }],
      ["pair", d => { d[40] ^= 1; }],
      ["status", d => { d[144] = 0; }],
      ["confidence", d => { d.writeBigUInt64LE(2_000_000_000n, 112); }],
      ["future time", d => { d.writeBigInt64LE(svm.getClock().unixTimestamp + 1n, 120); }],
      ["future slot", d => { d.writeBigUInt64LE(svm.getClock().slot + 1n, 128); }],
      ["replay", d => { d.writeBigUInt64LE(0n, 136); }],
      ["equivocation", d => { d.writeBigUInt64LE(4_000_000_000n, 104); }],
    ];
    const unchanged = [fixture.market, borrowPosition, fixture.baseReserveVault, fixture.quoteReserveVault,
      fixture.ownerBaseAccount, fixture.ownerQuoteAccount];
    for (const [label, mutate] of mutations) {
      svm.expireBlockhash();
      const data = Buffer.from(source.data); mutate(data);
      svm.setAccount(oracle.key, {...source, data});
      const before = unchanged.map(key => Buffer.from(svm.getAccount(key)!.data));
      let error: unknown;
      try { await connection.sendTransaction(new Transaction().add(swap), [payer]); } catch (e) { error = e; }
      expect(String(error), label).to.include("Oracle");
      unchanged.forEach((key, i) => expect(Buffer.from(svm.getAccount(key)!.data).equals(before[i]), label).to.equal(true));
    }
    svm.setAccount(oracle.key, source);
    svm.expireBlockhash();
    const substituted = new TransactionInstruction({...swap, keys: swap.keys.filter(meta => !meta.pubkey.equals(oracle.key))});
    let missing: unknown;
    try { await connection.sendTransaction(new Transaction().add(substituted), [payer]); } catch (e) { missing = e; }
    expect(String(missing)).to.include("OracleAccountMissing");
    const now = svm.getClock(); now.unixTimestamp += 172_800n; now.slot += 432_000n; svm.setClock(now);
    svm.expireBlockhash();
    let stale: unknown;
    try { await connection.sendTransaction(new Transaction().add(...borrow.instructions), [payer]); } catch (e) { stale = e; }
    expect(String(stale)).to.include("OracleStale");
    // No feed is supplied. Repayment advances indexes and pays cash interest,
    // without granting execution authority to the old observation.
    const reserveBefore = (await getAccount(connection as any, fixture.quoteReserveVault)).amount;
    const repayTx = await program.methods.repay({repayAmount: new BN(100_000_000)}).accounts({
      market: fixture.market, futarchyAuthority, owner: payer.publicKey, debtAssetMint: fixture.quoteMint,
      collateralAssetMint: fixture.baseMint, reserveVault: fixture.quoteReserveVault, 
      ownerDebtAccount: fixture.ownerQuoteAccount, borrowPosition, referralPartner: null, referralAccrual: null,
      tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      eventAuthority: eventAuthority(), program: DUSK_PROGRAM_ID,
    }).transaction();
    await connection.sendTransaction(repayTx, [payer]);
    const position = accountCoder.decode("BorrowPosition", Buffer.from(svm.getAccount(borrowPosition)!.data)) as any;
    expect(position.fixed_quote_shares.toString()).to.equal("0");
    // Interest cash lands in the reserve vault with the principal.
    const paid = cpiEvent(repayTx, "borrowInterestPaid");
    expect(BigInt(paid.interestPaid.toString()) > 0n).to.equal(true);
    expect((await getAccount(connection as any, fixture.quoteReserveVault)).amount - reserveBefore)
      .to.equal(BigInt(cpiEvent(repayTx, "marketDebtUpdated").cashCredit.toString()));
  });

  it("executes bounded OP-GAMM swaps with authenticated feeds and both hLP vaults", async function () {
    this.timeout(180_000);
    const sdkProgram = createDuskProgram({provider: program.provider});
    const sdk = new DuskWrite(sdkProgram);
    for (const lambda of [0,2500,5000,9999]) {
      for (const amp of [1,4,32,2000]) {
        const config=marketConfig();
        config.amm.peakAmplificationNad=new BN(amp*1_000_000_000);
        config.amm.coreHalfWidthBps=amp===1?0:amp===4?1000:amp===32?100:1;
        config.amm.fadeWidthBps=amp===4?4000:0;
        const oracle=normalizedTestOracle(lambda);
        const {key,metas}=oracle;
        const fixture=await addBalancedLiquidity(199,config,{
          baseDeposit:100_000_000,quoteDeposit:200_000_000,minSrlp:1,
          baseMint:1_000_000_000,quoteMint:2_000_000_000,
        },6,TOKEN_PROGRAM_ID,undefined,async fixture=>oracle.publish(fixture),oracle.policy);
        for (const phase of [0,1,2,3]) {
          svm.expireBlockhash();
          const hlp=phase>0;
          if (phase>=2) {
            const now=svm.getClock();
            now.slot+=108_000n;now.unixTimestamp+=43_200n;svm.setClock(now);
            const account=svm.getAccount(key)!;
            const data=Buffer.from(account.data);
            data.writeBigUInt64LE(phase===2?4_000_000_000n:2_500_000_000n,104);
            data.writeBigInt64LE(now.unixTimestamp,120);data.writeBigUInt64LE(now.slot,128);
            data.writeBigUInt64LE(BigInt(phase),136);svm.setAccount(key,{...account,data});
          }
          if (phase===1) {
            await openBaseHedge(fixture,2_000_000,undefined,lambda===0?[]:metas);
            await openQuoteHedge(fixture,4_000_000,undefined,lambda===0?[]:metas);
          }
          const before=(await getAccount(connection as any,fixture.ownerBaseAccount)).amount;
          const quoteBefore=(await getAccount(connection as any,fixture.ownerQuoteAccount)).amount;
          const ix=await sdk.buildSwapInstruction({market:fixture.market,trader:payer.publicKey,
            assetInMint:fixture.baseMint,assetOutMint:fixture.quoteMint,exactAssetIn:phase>=2?100_000:1_000_000,minAssetOut:1});
          if (lambda>0) expect(ix.keys.some(meta=>meta.pubkey.equals(key))).to.equal(true);
          else expect(ix.keys.some(meta=>meta.pubkey.equals(key))).to.equal(false);
          const tx=new Transaction().add(ComputeBudgetProgram.requestHeapFrame({bytes:256*1024}),
            ComputeBudgetProgram.setComputeUnitLimit({units:1_400_000}),ix);
          const measured=await connection.sendTransactionMeasured(tx,[payer]);
          console.log(`OP swap amp=${amp} lambda=${lambda} hlp=${hlp} phase=${phase}: ${measured.computeUnits} CU`);
          const received=(await getAccount(connection as any,fixture.ownerQuoteAccount)).amount-quoteBefore;
          expect(received>0n).to.equal(true);
          const reverse=await sdk.buildSwapInstruction({market:fixture.market,trader:payer.publicKey,
            assetInMint:fixture.quoteMint,assetOutMint:fixture.baseMint,exactAssetIn:received,minAssetOut:1});
          const returned = await connection.sendTransactionMeasured(new Transaction().add(ComputeBudgetProgram.requestHeapFrame({bytes:256*1024}),
            ComputeBudgetProgram.setComputeUnitLimit({units:1_400_000}),reverse),[payer]);
          console.log(`OP reverse amp=${amp} lambda=${lambda} hlp=${hlp} phase=${phase}: ${returned.computeUnits} CU`);
          expect((await getAccount(connection as any,fixture.ownerBaseAccount)).amount<=before).to.equal(true);
        }
        if (lambda===2500 && amp===4) {
          const operator=new DuskOperator(sdkProgram);
          const bundle=await operator.announce({market:fixture.market,payer:payer.publicKey,operator:payer.publicKey,
            metadata:{version:1,title:"Curve ramp",descriptionUri:"ipfs://curve-ramp",descriptionSha256:Array(32).fill(4),descriptionLen:1},
            updates:[{kind:"concentration",peakAmplificationNad:new BN(8_000_000_000),coreHalfWidthBps:1000,
              fadeWidthBps:4000,rampDurationSlots:new BN(432_000)}]});
          await connection.sendTransaction(bundle.transaction,[payer]);
          operatorAtSlot((await operator.proposal(bundle.proposal)).executeAfterSlot);
          const refresh=()=>{
            const now=svm.getClock(), account=svm.getAccount(key)!, data=Buffer.from(account.data);
            data.writeBigInt64LE(now.unixTimestamp,120);data.writeBigUInt64LE(now.slot,128);
            data.writeBigUInt64LE(data.readBigUInt64LE(136)+1n,136);svm.setAccount(key,{...account,data});
          };
          refresh();
          const shapeBefore=(accountCoder.decode("Market",Buffer.from(svm.getAccount(fixture.market)!.data)) as any).config.amm;
          const executed=await connection.sendTransactionMeasured(
            (await operator.execute({market:fixture.market,proposal:bundle.proposal})).transaction,[payer]);
          // The market's ramp record follows the applied shape; the event keeps where the ramp started.
          const scheduled=cpiEvent(executed.transaction,"concentrationRampScheduled");
          expect(scheduled.market.equals(fixture.market)&&scheduled.proposal.equals(bundle.proposal)).to.equal(true);
          expect(scheduled.start.peakAmplificationNad.toString()).to.equal(shapeBefore.peak_amplification_nad.toString());
          expect(scheduled.target.peakAmplificationNad.toString()).to.equal("8000000000");
          expect([scheduled.target.coreHalfWidthBps,scheduled.target.fadeWidthBps]).to.deep.equal([1000,4000]);
          expect(scheduled.endSlot.sub(scheduled.startSlot).toString()).to.equal("432000");
          operatorAtSlot(svm.getClock().slot+432_000n);refresh();
          const rampSwap=await sdk.buildSwapTransaction({market:fixture.market,trader:payer.publicKey,
            assetInMint:fixture.baseMint,assetOutMint:fixture.quoteMint,exactAssetIn:100_000,minAssetOut:1});
          const rampResult = await connection.sendTransactionMeasured(rampSwap,[payer]);
          console.log(`OP ramp swap: ${rampResult.computeUnits} CU`);
        }
        if (lambda>0) {
          svm.expireBlockhash();
          const remaining=[...await sdk.hlpRemainingAccounts(fixture.market),...metas];
          const position=await openQuoteDebtLeverage(fixture,10_000,remaining,20_000,1,true);
          console.log(`OP leverage open amp=${amp} lambda=${lambda}: ${position.measurement.computeUnits} CU`);
          const close=await sdk.instruction("closeLeverage",{closeBps:10_000,debtAsset:1,minAmountOut:new BN(0)}, {
            accounts:{market:fixture.market,futarchyAuthority,positionOwner:payer.publicKey,
              leveragePosition:position.leveragePosition,debtMint:fixture.quoteMint,collateralMint:fixture.baseMint,
              debtReserveVault:fixture.quoteReserveVault,collateralReserveVault:fixture.baseReserveVault,
              leverageCollateralVault:position.leverageCollateralVault,
              ownerDebtAccount:fixture.ownerQuoteAccount,delegateFeeRecipient:null,delegateExecutorAccount:null,
              referralPartner:null,referralAccrual:null,leverageDelegation:null,delegatedProgram:null,
              authority:payer.publicKey,tokenProgram:TOKEN_PROGRAM_ID,token2022Program:TOKEN_2022_PROGRAM_ID},
            remainingAccounts:await sdk.hlpRemainingAccounts(fixture.market),
          });
          const measured=await connection.sendTransactionMeasured(new Transaction().add(
            ComputeBudgetProgram.requestHeapFrame({bytes:256*1024}),ComputeBudgetProgram.setComputeUnitLimit({units:1_400_000}),close),[payer]);
          console.log(`OP leverage close amp=${amp} lambda=${lambda}: ${measured.computeUnits} CU`);
          expect(svm.getAccount(position.leveragePosition)).to.equal(null);
        }
      }
    }
  });

  it("opens referred leverage across a curve-ramp step on the default heap", async function () {
    const config = marketConfig();
    Object.assign(config.amm, { peakAmplificationNad: new BN(4_000_000_000), coreHalfWidthBps: 100, fadeWidthBps: 400 });
    const fixture = await addBalancedLiquidity(931, config, {
      baseDeposit: 100_000_000, quoteDeposit: 200_000_000, minSrlp: 1, baseMint: 500_000_000, quoteMint: 500_000_000,
    });
    await openBaseHedge(fixture, 10_000_000);
    await openQuoteHedge(fixture, 20_000_000);
    await configureReferralPartner(payer.publicKey, 5_000);
    const sdkProgram = createDuskProgram({ provider: program.provider });
    const sdk = new DuskWrite(sdkProgram);
    const operator = new DuskOperator(sdkProgram);
    const bundle = await operator.announce({ market: fixture.market, payer: payer.publicKey, operator: payer.publicKey,
      metadata: { version: 1, title: "Curve ramp", descriptionUri: "ipfs://curve-ramp", descriptionSha256: Array(32).fill(4), descriptionLen: 1 },
      updates: [{ kind: "concentration", peakAmplificationNad: new BN(8_000_000_000), coreHalfWidthBps: 100,
        fadeWidthBps: 400, rampDurationSlots: new BN(432_000) }] });
    await connection.sendTransaction(bundle.transaction, [payer]);
    operatorAtSlot((await operator.proposal(bundle.proposal)).executeAfterSlot);
    await connection.sendTransaction((await operator.execute({ market: fixture.market, proposal: bundle.proposal })).transaction, [payer]);
    operatorAtSlot(svm.getClock().slot + 10_000n);

    const peak = () => (accountCoder.decode("Market", Buffer.from(svm.getAccount(fixture.market)!.data)) as any)
      .config.amm.peak_amplification_nad.toString();
    expect(peak()).to.equal("4000000000");
    // The heaviest opening: both hedged vaults, the side's first leverage
    // vault, a referral and a due ramp step.
    const positionId = Keypair.generate().publicKey;
    const opening = await sdk.referredOpenLeverage(
      { positionId, debtAsset: "quote", marginAmount: 2_000_000, multiplierBps: 20_000, minCollateralOut: 1 },
      { payer: payer.publicKey, referrer: payer.publicKey, market: fixture.market, debtMint: fixture.quoteMint, accounts: {
        owner: payer.publicKey, payer: payer.publicKey, futarchyAuthority,
        leveragePosition: deriveLeveragePositionAddress(fixture.market, payer.publicKey, positionId)[0],
        debtMint: fixture.quoteMint, collateralMint: fixture.baseMint,
        debtReserveVault: fixture.quoteReserveVault, collateralReserveVault: fixture.baseReserveVault,
        leverageCollateralVault: deriveLeverageCollateralVaultAddress(fixture.market, fixture.baseMint)[0],
        ownerDebtAccount: fixture.ownerQuoteAccount, tokenProgram: TOKEN_PROGRAM_ID, token2022Program: TOKEN_2022_PROGRAM_ID,
      } });
    // Callers that build their own transaction rarely request a heap frame.
    const [heap, ...rest] = opening.transaction.instructions;
    expect(heap.programId.equals(ComputeBudgetProgram.programId) && heap.data[0] === 1).to.equal(true);
    await connection.sendTransaction(new Transaction().add(...rest), [payer]);
    trackV2Instruction("openLeverage", this.test?.title);
    expect(BigInt(peak()) > 4_000_000_000n).to.equal(true);
  });

  it("charges the launch premium on one routed buy and rejects same-market repeats until expiry", async function () {
    const config = marketConfig();
    config.amm.launchRateLimitAsset = 2;
    config.amm.launchRateLimitReferenceNad = new BN(500_000);
    config.amm.launchRateLimitIncrementBps = 10;
    config.amm.launchRateLimitMaxFeeBps = 100;
    config.amm.launchRateLimitDurationSeconds = new BN(3_600);
    const fixture = await addBalancedLiquidity(280, config);
    const sdk = new DuskWrite(createDuskProgram({ provider: program.provider }));
    const buy = await sdk.buildSwapInstruction({
      market: fixture.market, trader: payer.publicKey, assetInMint: fixture.baseMint,
      assetOutMint: fixture.quoteMint, traderAssetInAccount: fixture.ownerBaseAccount,
      traderAssetOutAccount: fixture.ownerQuoteAccount, exactAssetIn: 1_000, minAssetOut: 1,
    });
    const sell = await sdk.buildSwapInstruction({
      market: fixture.market, trader: payer.publicKey, assetInMint: fixture.quoteMint,
      assetOutMint: fixture.baseMint, traderAssetInAccount: fixture.ownerQuoteAccount,
      traderAssetOutAccount: fixture.ownerBaseAccount, exactAssetIn: 1_000, minAssetOut: 1,
    });
    const [actor] = PublicKey.findProgramAddressSync(
      [Buffer.from("actor"), payer.publicKey.toBuffer()], OPERATOR_ADAPTER_PROGRAM_ID
    );
    const adapterKeys = [
      { pubkey: payer.publicKey, isSigner: true, isWritable: true },
      { pubkey: actor, isSigner: false, isWritable: false },
      { pubkey: buy.programId, isSigner: false, isWritable: false },
    ];
    const forward = (mode: number) => new TransactionInstruction({
      programId: OPERATOR_ADAPTER_PROGRAM_ID,
      keys: [
        ...adapterKeys,
        ...buy.keys,
        ...(mode === 3 ? [{ pubkey: OPERATOR_ADAPTER_PROGRAM_ID, isSigner: false, isWritable: false }] : []),
      ],
      data: Buffer.concat([Buffer.from([mode]), buy.data]),
    });
    const forwardPair = (first: TransactionInstruction, second: TransactionInstruction) =>
      new TransactionInstruction({
        programId: OPERATOR_ADAPTER_PROGRAM_ID,
        keys: [...adapterKeys, ...first.keys, ...second.keys],
        data: Buffer.concat([Buffer.from([2, first.keys.length, first.data.length]), first.data, second.data]),
      });
    const routed = forward(0);
    const before = (await getAccount(connection as any, fixture.ownerQuoteAccount)).amount;
    const budget = ComputeBudgetProgram.setComputeUnitLimit({ units: 400_000 });
    // Compiling the transaction makes this read-only market meta writable.
    budget.keys.push({ pubkey: fixture.market, isSigner: false, isWritable: false });
    const routedBuy = new Transaction().add(
      budget,
      createAssociatedTokenAccountIdempotentInstruction(
        payer.publicKey, fixture.ownerQuoteAccount, payer.publicKey, fixture.quoteMint,
      ),
      routed,
    );
    await connection.sendTransaction(routedBuy, [payer]);
    const after = (await getAccount(connection as any, fixture.ownerQuoteAccount)).amount;
    expect(after > before).to.equal(true);
    // This buy is twice the reference size, so 30 bps plus one 10 bps
    // increment charges four atoms on an input of 1,000.
    expect(cpiEvent(routedBuy, "swapExecuted").baseFee.toString()).to.equal("4");
    const inputAfter = (await getAccount(connection as any, fixture.ownerBaseAccount)).amount;
    for (const instructions of [
      [forwardPair(buy, buy)], [routed, routed], [buy, routed], [routed, buy], [forward(3)],
    ]) {
      svm.expireBlockhash();
      let failure: unknown;
      try {
        await connection.sendTransaction(new Transaction().add(...instructions), [payer]);
      } catch (error) {
        failure = error;
      }
      expect(String(failure)).to.include("LaunchRateLimitSplitTransaction");
      expect((await getAccount(connection as any, fixture.ownerQuoteAccount)).amount).to.equal(after);
      expect((await getAccount(connection as any, fixture.ownerBaseAccount)).amount).to.equal(inputAfter);
    }
    for (const [first, second, fees] of [
      [sell, buy, ["3", "4"]],
      [buy, sell, ["4", "3"]],
    ] as const) {
      svm.expireBlockhash();
      const route = new Transaction().add(
        ComputeBudgetProgram.setComputeUnitLimit({ units: 400_000 }),
        forwardPair(first, second),
      );
      await connection.sendTransaction(route, [payer]);
      expect(cpiEvents(route).filter(event => event.name === "swapExecuted")
        .map(event => event.data.baseFee.toString())).to.deep.equal(fees);
    }

    const clock = svm.getClock();
    const expired = svm.getClock();
    expired.unixTimestamp += 3_600n;
    svm.setClock(expired);
    svm.expireBlockhash();
    try {
      const repeatedBuy = new Transaction().add(
        ComputeBudgetProgram.setComputeUnitLimit({ units: 400_000 }),
        forwardPair(buy, buy),
      );
      await connection.sendTransaction(repeatedBuy, [payer]);
      const fees = cpiEvents(repeatedBuy)
        .filter(event => event.name === "swapExecuted")
        .map(event => event.data.baseFee.toString());
      expect(fees).to.deep.equal(["3", "3"]);
    } finally {
      svm.setClock(clock);
    }
  });
});
