import assert from "node:assert/strict";
import { test } from "node:test";
import anchor from "@coral-xyz/anchor";
import { AddressLookupTableAccount, ComputeBudgetProgram, Keypair, PublicKey, TransactionInstruction } from "@solana/web3.js";
import { getAssociatedTokenAddressSync, TOKEN_2022_PROGRAM_ID, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import IDL from "../dist/idl_v2.js";
import { DuskHlpLiquidations } from "../dist/hlp-liquidation-client.js";
import { MARKET_LAYOUT_VERSION } from "../dist/constants.js";
import {
  DuskHlpExits,
  HLP_EXIT_UNBLOCK_MARGIN_BPS,
  SRLP_LOCKED_MINIMUM,
  hlpExitLookupTablePlan,
  hlpExitUnblockMinOut,
  hlpExitResidualAllowance,
  planHlpExitUnblock,
} from "../dist/hlp-exit-unblock.js";
import { DuskTransactionSizeError } from "../dist/transaction-size.js";

const U64_MAX = (1n << 64n) - 1n;

function fixture() {
  const keys = Array.from({ length: 13 }, (_, i) => Keypair.fromSeed(new Uint8Array(32).fill(i + 1)).publicKey);
  const [programId, market, owner, baseMint, quoteMint, baseReserve, quoteReserve,
    , , baseHlpMint, quoteHlpMint, srlpMint, routeProgram] = keys;
  const program = new anchor.Program({ ...IDL, address: programId.toBase58() }, {
    connection: { getAccountInfo: async () => ({ owner: TOKEN_PROGRAM_ID }) },
    wallet: { publicKey: owner }, publicKey: owner,
  });
  // No hLP supply, so settlement takes no hLP prefix.
  const inactive = { hlpSupply: new anchor.BN(0), residualExposure: new anchor.BN(0) };
  program.account.market.fetch = async () => ({ version: MARKET_LAYOUT_VERSION,
    amm: { frozenHlpMask: 1 }, srlpMint,
    debt: { baseBorrowIndexNad: new anchor.BN(1_000_000_000), quoteBorrowIndexNad: new anchor.BN(1_000_000_000) },
    baseSide: { assetMint: baseMint, reserveVault: baseReserve, hlpMint: baseHlpMint },
    quoteSide: { assetMint: quoteMint, reserveVault: quoteReserve, hlpMint: quoteHlpMint },
    // The base-target vault owes 200 of quote funding interest.
    baseHlpVault: { srlpVault: baseReserve, debtPrincipal: new anchor.BN(1_000), debtShares: new anchor.BN(1_200), ...inactive },
    quoteHlpVault: { srlpVault: quoteReserve, debtPrincipal: new anchor.BN(5_000), debtShares: new anchor.BN(5_000), ...inactive },
  });
  const client = new DuskHlpLiquidations(program);
  const setup = new TransactionInstruction({ programId: baseMint, keys: [], data: Buffer.alloc(0) });
  const exit = new TransactionInstruction({ programId: baseHlpMint, keys: [], data: Buffer.alloc(0) });
  const withdrawals = [];
  client.write.withdrawSingleSided = async (amounts, options) => {
    withdrawals.push(amounts);
    assert.ok(options.owner.equals(owner));
    return { setupInstructions: [setup], actionInstruction: exit };
  };
  const exitOptions = { market, owner, targetHlpMint: baseHlpMint, baseMint, quoteMint };
  const route = new TransactionInstruction({ programId: routeProgram, keys: [], data: Buffer.alloc(0) });
  return { program, client, market, owner, setup, exit, withdrawals, exitOptions, route };
}

const quote = (full, fields = {}) => ({ targetAsset: 0, full,
  payment: new anchor.BN(100), collateralDebit: new anchor.BN(120), collateralCredit: new anchor.BN(120),
  borrowedClaim: new anchor.BN(600), reserveCredit: new anchor.BN(98), discountBps: 0, ...fields });
const beginArgs = (program, plan) => program.coder.instruction.decode(plan.beginInstruction.data).data.args;

test("a holder can close a terminal hLP vault and burn receipts atomically", async () => {
  const { program, client, market, owner, setup, exit, withdrawals, exitOptions, route } = fixture();
  assert.equal(await client.isFrozen({ market, targetAsset: "base" }), true);
  assert.equal(await client.isFrozen({ market, targetAsset: "quote" }), false);
  // A terminal burn pays no principal, so an explicit zero floor is accepted.
  const holderExit = { hlpAmount: 25n, minTargetAmountOut: 0n, options: exitOptions };
  const native = await client.buildNativeCloseAndExit({ market, targetAsset: "base", exit: holderExit, maxSocializedLoss: 700n });
  const close = program.coder.instruction.decode(native.closeInstruction.data);
  assert.equal(close.name, "closeInsolventHlp");
  assert.equal(close.data.args.maxSocializedLoss.toString(), "700");
  assert.deepEqual(native.instructions.slice(1), [setup, native.closeInstruction, exit]);
  assert.deepEqual(withdrawals.at(-1), { hlpAmount: "25", minTargetAmountOut: "0" });

  client.preview = async () => quote(false);
  const flash = await client.buildFlash({ market, targetAsset: "base", buyer: owner, maxSocializedLoss: 0n,
    exit: { ...holderExit, minTargetAmountOut: 90n }, settleRemainingAccounts: [], route: () => [route] });
  assert.equal(flash.instructions[flash.beginIndex], flash.beginInstruction);
  assert.equal(flash.instructions[flash.settleIndex], flash.settleInstruction);
  assert.equal(flash.instructions[flash.beginIndex - 3], setup);
  assert.equal(flash.instructions.at(-1), exit);
  assert.equal(beginArgs(program, flash).settleIndex, flash.settleIndex);
  assert.deepEqual(withdrawals.at(-1), { hlpAmount: "25", minTargetAmountOut: "90" });
  await assert.rejects(client.buildNativeCloseAndExit({ market, targetAsset: "quote", exit: holderExit, maxSocializedLoss: 0n }),
    /Exit hLP mint differs/);
});

test("hLP recovery builders require a socialized-loss cap and an exit floor", async () => {
  const { client, market, owner, exitOptions, route } = fixture();
  let previews = 0;
  client.preview = async () => { previews++; return quote(false); };
  const holderExit = { hlpAmount: 25n, minTargetAmountOut: 0n, options: exitOptions };
  // No implicit u64::MAX loss tolerance on either path.
  await assert.rejects(client.buildNativeCloseAndExit({ market, targetAsset: "base", exit: holderExit }),
    /maxSocializedLoss is required/);
  await assert.rejects(client.buildFlash({ market, targetAsset: "base", buyer: owner, route: () => [route] }),
    /maxSocializedLoss is required/);
  assert.equal(previews, 0);
  // No implicit zero payout floor: omitted everywhere, and zero after a solvent rescue.
  const { minTargetAmountOut, ...unbounded } = holderExit;
  await assert.rejects(client.buildNativeCloseAndExit({ market, targetAsset: "base", exit: unbounded, maxSocializedLoss: 0n }),
    /minTargetAmountOut is required/);
  await assert.rejects(client.buildFlash({ market, targetAsset: "base", buyer: owner, maxSocializedLoss: 0n,
    exit: unbounded, route: () => [route] }), /minTargetAmountOut is required/);
  await assert.rejects(client.buildFlash({ market, targetAsset: "base", buyer: owner, maxSocializedLoss: 0n,
    exit: holderExit, route: () => [route] }), /positive exit\.minTargetAmountOut/);
});

test("a reviewed hLP flash quote bounds the plan and its capital write-off", async () => {
  const { program, client, market, owner, withdrawals, exitOptions, route } = fixture();
  client.preview = async () => { throw new Error("a supplied quote replaces the builder's preview"); };
  let context;
  const full = quote(true, { payment: new anchor.BN(150), collateralDebit: new anchor.BN(400), collateralCredit: new anchor.BN(390) });
  const terminal = await client.buildFlash({ market, targetAsset: "base", buyer: owner, allowFull: true, quote: full,
    exit: { hlpAmount: 25n, minTargetAmountOut: 0n, options: exitOptions },
    route: (ctx) => { context = ctx; return [route]; } });
  const args = beginArgs(program, terminal);
  // Base-target vault principal 1,000 less recovery 600 + 98, plus the 200
  // of funding interest a terminal settlement may cancel and 1% headroom.
  assert.equal(args.maxSocializedLoss.toString(), "504");
  assert.equal(args.maxPayment.toString(), "150");
  assert.equal(args.maxCollateralDebit.toString(), "400");
  assert.equal(args.minCollateralCredit.toString(), "390");
  assert.equal(args.allowFull, true);
  assert.equal(context.quote, full);
  assert.equal(context.requiredPaymentCredit, 150n);
  assert.deepEqual(withdrawals.at(-1), { hlpAmount: "25", minTargetAmountOut: "0" });

  const covered = await client.buildFlash({ market, targetAsset: "base", buyer: owner, allowFull: true,
    quote: quote(true, { borrowedClaim: new anchor.BN(2_000) }), route: () => [route] });
  // Principal is covered, but canceled interest still bounds the loss.
  assert.equal(beginArgs(program, covered).maxSocializedLoss.toString(), "202");
  const partial = await client.buildFlash({ market, targetAsset: "base", buyer: owner, quote: quote(false), route: () => [route] });
  assert.equal(beginArgs(program, partial).maxSocializedLoss.toString(), "0");
  // An explicit cap overrides the derived one.
  const explicit = await client.buildFlash({ market, targetAsset: "base", buyer: owner, allowFull: true, quote: full,
    maxSocializedLoss: U64_MAX, route: () => [route] });
  assert.equal(beginArgs(program, explicit).maxSocializedLoss.toString(), U64_MAX.toString());

  await assert.rejects(client.buildFlash({ market, targetAsset: "base", buyer: owner, quote: full, route: () => [route] }),
    /set allowFull explicitly/);
  await assert.rejects(client.buildFlash({ market, targetAsset: "quote", buyer: owner, quote: full, route: () => [route] }),
    /other hLP vault/);
});

// A pool emptied to the locked minimum beside both vaults, about two days
// after its last trade (the LiteSVM case, at a 2:1 reserve ratio). The base
// vault owes 500,000 quote atoms of funding and the quote vault 20,000 base
// atoms; 11,000 atoms of each are ordinary.
const BN = anchor.BN;
const atomsNad = (atoms) => new BN((BigInt(atoms) * 1_000_000n).toString()); // 6-decimal mints, amount scale 12
function emptiedPool(overrides = {}) {
  const market = {
    version: MARKET_LAYOUT_VERSION, reduceOnly: false,
    baseSide: { assetDecimals: 6, shares: { srlpSupply: new BN(7_000_011_000), forfeitedSrlpSupply: new BN(0) } },
    quoteSide: { assetDecimals: 6 },
    // The stored indexes are stale; the preview's accrued ones are read.
    debt: { baseBorrowIndexNad: new BN(1_000_000_000), quoteBorrowIndexNad: new BN(1_000_000_000) },
    // Legs equal to the vaults' claims at the preview's reserves: no residual.
    baseHlpVault: { debtShares: new BN(1_000_000), debtPrincipal: new BN(1_000_000), srlpShares: new BN(6_000_000_000),
      quoteHlpLiveReserve: new BN((10_000_000_000n * 6_000_000_000n / 7_000_011_000n).toString()) },
    quoteHlpVault: { debtShares: new BN(100_000), debtPrincipal: new BN(100_000), srlpShares: new BN(1_000_000_000),
      baseHlpLiveReserve: new BN((5_000_000_000n * 1_000_000_000n / 7_000_011_000n).toString()) },
    amm: { frozenHlpMask: 0 },
    tranches: { juniorReserveShares: new BN(10_000) },
    ...overrides.market,
  };
  const preview = {
    base: { borrowIndexNad: new BN(1_200_000_000), spotPriceE18: new BN("2000000000000000000") },
    quote: { borrowIndexNad: new BN(1_500_000_000) },
    amm: {
      ordinaryBaseReserveNad: atomsNad(11_000), ordinaryQuoteReserveNad: atomsNad(11_000),
      executableBaseReserve: new BN(5_000_000_000), executableQuoteReserve: new BN(10_000_000_000),
      ...overrides.amm,
    },
  };
  return { market, preview };
}

test("an hLP exit beside an emptied pool plans an srLP deposit of twice the funding owed, paired at the curve reserves", () => {
  const plan = planHlpExitUnblock(emptiedPool());
  assert.equal(HLP_EXIT_UNBLOCK_MARGIN_BPS, 20_000);
  assert.equal(plan.required, true);
  assert.deepEqual(plan.owedFunding, { base: 20_000n, quote: 500_000n });
  assert.deepEqual(plan.ordinaryInventory, { base: 11_000n, quote: 11_000n });
  assert.equal(plan.ordinarySrlp, 0n);
  assert.equal(plan.unavailable, undefined);
  // Quote needs 1,000,000 atoms, which pairs with 500,000 base at the 2:1
  // reserves: more than the 40,000 base the quote vault's funding needs.
  assert.deepEqual(plan.deposit, { base: 500_000n, quote: 1_000_000n });
  // A larger base need sets both sides instead.
  const baseHeavy = emptiedPool({ market: { quoteHlpVault: { debtShares: new BN(10_000_000), debtPrincipal: new BN(10_000_000), srlpShares: new BN(1_000_000_000) } } });
  const heavy = planHlpExitUnblock(baseHeavy);
  assert.deepEqual(heavy.owedFunding, { base: 2_000_000n, quote: 500_000n });
  assert.deepEqual(heavy.deposit, { base: 4_000_000n, quote: 8_000_000n });
  // srLP held outside the vaults, the locked minimum, junior and forfeited shares.
  const held = planHlpExitUnblock(emptiedPool({ market: { baseSide: { assetDecimals: 6,
    shares: { srlpSupply: new BN(7_000_011_000 + 250), forfeitedSrlpSupply: new BN(50) } } } }));
  assert.equal(held.ordinarySrlp, 200n);
  assert.equal(SRLP_LOCKED_MINIMUM, 1_000n);
  // The margin scales the deposit; below one times it is refused.
  assert.deepEqual(planHlpExitUnblock({ ...emptiedPool(), marginBps: 15_000 }).deposit, { base: 375_000n, quote: 750_000n });
  assert.throws(() => planHlpExitUnblock({ ...emptiedPool(), marginBps: 9_999 }), /marginBps/);
});

test("the plain exit stays when the ordinary inventory covers the funding with the margin", () => {
  // Exactly twice each asset's funding is enough.
  const covered = planHlpExitUnblock(emptiedPool({ amm: { ordinaryBaseReserveNad: atomsNad(40_000), ordinaryQuoteReserveNad: atomsNad(1_000_000) } }));
  assert.equal(covered.required, false);
  assert.deepEqual(covered.deposit, { base: 0n, quote: 0n });
  // One atom short on either side is not.
  assert.equal(planHlpExitUnblock(emptiedPool({ amm: { ordinaryBaseReserveNad: atomsNad(40_000), ordinaryQuoteReserveNad: atomsNad(999_999) } })).required, true);
  assert.equal(planHlpExitUnblock(emptiedPool({ amm: { ordinaryBaseReserveNad: atomsNad(39_999), ordinaryQuoteReserveNad: atomsNad(1_000_000) } })).required, true);
  // With no funding owed the locked minimum is enough: the settlement pays nothing.
  const { market, preview } = emptiedPool();
  const settled = planHlpExitUnblock({ market, preview: { ...preview, base: { borrowIndexNad: new BN(1_000_000_000) }, quote: { borrowIndexNad: new BN(1_000_000_000) } } });
  assert.equal(settled.required, false);
  assert.deepEqual(settled.owedFunding, { base: 0n, quote: 0n });
});

test("a frozen vault's funding is left out, and a market refusing deposits is reported", () => {
  // The base vault is frozen: only the quote vault's base funding counts.
  const frozen = planHlpExitUnblock(emptiedPool({ market: { amm: { frozenHlpMask: 1 } } }));
  assert.deepEqual(frozen.owedFunding, { base: 20_000n, quote: 0n });
  assert.equal(frozen.required, true);
  assert.equal(frozen.unavailable, "frozenVault");
  assert.equal(planHlpExitUnblock(emptiedPool({ market: { amm: { frozenHlpMask: 3 } } })).required, false);
  assert.equal(planHlpExitUnblock(emptiedPool({ market: { reduceOnly: true } })).unavailable, "reduceOnly");
  assert.equal(planHlpExitUnblock(emptiedPool({ amm: { executableBaseReserve: new BN(0) } })).unavailable, "emptyPool");
  assert.throws(() => planHlpExitUnblock(emptiedPool({ market: { version: MARKET_LAYOUT_VERSION - 1 } })), /Unsupported Dusk market layout/);
});

test("the withdrawal floors subtract each side's funding with accrual headroom and scale to the srLP burned", () => {
  const plan = { owedFunding: { base: 20_000n, quote: 500_000n } };
  const deposit = { baseReserveCredit: new BN(500_000), quoteReserveCredit: new BN(1_000_000), srlpAmount: new BN(700) };
  // (credit - funding * 1.1 - 2) less 1%.
  assert.deepEqual(hlpExitUnblockMinOut({ plan, deposit, srlpAmount: 700n }), { base: 473_218n, quote: 445_498n });
  assert.deepEqual(hlpExitUnblockMinOut({ plan, deposit, srlpAmount: 350n, slippageBps: 0 }), { base: 238_999n, quote: 224_999n });
  assert.deepEqual(hlpExitUnblockMinOut({ plan: { owedFunding: { base: 500_000n, quote: 0n } }, deposit, srlpAmount: 700n, slippageBps: 0 }),
    { base: 0n, quote: 999_998n });
  assert.throws(() => hlpExitUnblockMinOut({ plan, deposit, srlpAmount: 701n }), /srlpAmount/);
  assert.throws(() => hlpExitUnblockMinOut({ plan, deposit, srlpAmount: 700n, slippageBps: 10_001 }), /slippageBps/);
});

test("the withdrawal floors make room for the deposit's share of a vault residual the exit settles", () => {
  const { market, preview } = emptiedPool();
  assert.deepEqual(hlpExitResidualAllowance({ market, preview, srlpAmount: 50_000n }), { base: 0n, quote: 0n });
  // The base vault holds a million quote atoms beyond its leg: the exit's
  // rebuild hands the owners that quote for its value in base, at the spot of
  // 2 quote per base, and the deposit owns 50,000 of 61,000 owner shares.
  const claim = 10_000_000_000n * 6_000_000_000n / 7_000_011_000n;
  const surplus = { ...market, baseHlpVault: { ...market.baseHlpVault, quoteHlpLiveReserve: new BN((claim - 1_000_000n).toString()) } };
  // ceil(500,000 * 50,000 / 61,000 * 1.1) + 2.
  assert.deepEqual(hlpExitResidualAllowance({ market: surplus, preview, srlpAmount: 50_000n }), { base: 450_822n, quote: 0n });
  // A shortfall instead takes quote from the withdrawal.
  const short = { ...market, baseHlpVault: { ...market.baseHlpVault, quoteHlpLiveReserve: new BN((claim + 1_000_000n).toString()) } };
  assert.deepEqual(hlpExitResidualAllowance({ market: short, preview, srlpAmount: 50_000n }), { base: 0n, quote: 901_642n });
  // A frozen vault is not rebuilt.
  assert.deepEqual(hlpExitResidualAllowance({ market: { ...surplus, amm: { frozenHlpMask: 1 } }, preview, srlpAmount: 50_000n }), { base: 0n, quote: 0n });
});

test("the lookup table holds every account of the bundle but its signers", () => {
  const keys = Array.from({ length: 30 }, (_, i) => Keypair.fromSeed(new Uint8Array(32).fill(i + 100)).publicKey);
  const payer = keys[0];
  const ix = (programId, accounts) => new TransactionInstruction({ programId, data: Buffer.alloc(0),
    keys: accounts.map((pubkey) => ({ pubkey, isSigner: pubkey.equals(payer), isWritable: true })) });
  // The payer creates an account for itself unsigned, as the srLP account's owner.
  const unsigned = new TransactionInstruction({ programId: keys[27], data: Buffer.alloc(0),
    keys: [{ pubkey: payer, isSigner: false, isWritable: false }] });
  const plan = hlpExitLookupTablePlan({ payer, recentSlot: 7, instructions: [
    ix(keys[1], [payer, ...keys.slice(2, 15)]), ix(keys[1], [payer, ...keys.slice(10, 26)]), ix(keys[26], [keys[2]]), unsigned,
  ] });
  assert.equal(plan.addresses.length, 27);
  assert.equal(plan.addresses.some((key) => key.equals(payer)), false);
  assert.ok(plan.addresses.some((key) => key.equals(keys[26])));
  assert.equal(plan.extendInstructions.length, 2);
});

function exitClient() {
  const keys = Array.from({ length: 16 }, (_, i) => Keypair.fromSeed(new Uint8Array(32).fill(i + 40)).publicKey);
  const [programId, market, owner, baseMint, quoteMint, baseHlpMint, srlpMint, ownerBase, ownerQuote] = keys;
  const program = new anchor.Program({ ...IDL, address: programId.toBase58() }, {
    connection: { getAccountInfo: async () => ({ owner: TOKEN_PROGRAM_ID }) },
    wallet: { publicKey: owner }, publicKey: owner,
  });
  const client = new DuskHlpExits(program);
  const pool = emptiedPool();
  const state = { ...pool.market, srlpMint };
  const calls = { previews: [], add: [], remove: [] };
  client.get.market = async () => state;
  client.get.previewMarket = async () => pool.preview;
  // The program pairs a deposit at the curve reserves, exactly.
  client.get.previewAddLiquidity = async (params) => {
    calls.previews.push(params);
    const base = BigInt(params.baseDepositAmount.toString()), quote = BigInt(params.quoteDepositAmount.toString());
    const used = base * 2n < quote ? base : quote / 2n;
    return { requestedBaseAmount: params.baseDepositAmount, requestedQuoteAmount: params.quoteDepositAmount,
      baseReserveCredit: new BN(used.toString()), quoteReserveCredit: new BN((used * 2n).toString()), srlpAmount: new BN((used / 10n).toString()) };
  };
  const tagged = (tag) => new TransactionInstruction({ programId, keys: [{ pubkey: owner, isSigner: true, isWritable: true }], data: Buffer.from([tag]) });
  const exitBuild = { setupInstructions: [tagged(1)], actionInstruction: tagged(2),
    transaction: { instructions: [ComputeBudgetProgram.requestHeapFrame({ bytes: 256 * 1024 }), ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }), tagged(1), tagged(2)] } };
  client.write.withdrawSingleSided = async (params, options) => {
    assert.equal(options.marketSnapshot, state);
    return exitBuild;
  };
  client.write.addLiquidityInstruction = async (params) => { calls.add.push(params); return tagged(3); };
  client.write.removeLiquidityInstruction = async (params) => { calls.remove.push(params); return tagged(4); };
  const options = { payer: owner, owner, market, targetHlpMint: baseHlpMint, baseMint, quoteMint, accounts: {},
    ownerBaseAccount: ownerBase, ownerQuoteAccount: ownerQuote, recentBlockhash: keys[15].toBase58() };
  return { client, pool, state, calls, exitBuild, options, owner, srlpMint, ownerBase, ownerQuote };
}

test("the bundled exit deposits, exits and withdraws exactly the srLP the deposit mints", async () => {
  const { client, calls, exitBuild, options, owner, srlpMint, ownerBase, ownerQuote } = exitClient();
  const built = await client.buildExit({ hlpAmount: 10n, minTargetAmountOut: 1n }, options);
  assert.equal(built.plan.required, true);
  assert.equal(built.transaction.version, "legacy");
  const srlpAccount = getAssociatedTokenAddressSync(srlpMint, owner, true, TOKEN_2022_PROGRAM_ID);
  const data = built.instructions.map((ix) => ix.data[0]);
  assert.equal(built.instructions[0].programId.equals(ComputeBudgetProgram.programId), true);
  assert.equal(built.instructions[1].programId.equals(ComputeBudgetProgram.programId), true);
  // Budgets, the exit's setup, the canonical srLP account, then deposit, exit and withdrawal.
  assert.deepEqual([data[2], data[4], data[5], data[6]], [1, 3, 2, 4]);
  assert.ok(built.instructions[3].keys.some((key) => key.pubkey.equals(srlpAccount)));
  assert.equal(built.instructions[5], exitBuild.actionInstruction);
  const [add] = calls.add, [remove] = calls.remove;
  assert.equal(add.baseDepositAmount, "500000");
  assert.equal(add.quoteDepositAmount, "1000000");
  assert.ok(add.ownerBaseAccount.equals(ownerBase) && add.ownerQuoteAccount.equals(ownerQuote) && add.ownerSrlpAccount.equals(srlpAccount));
  assert.equal(add.minSrlpAmount, 50_000n);
  assert.equal(remove.srlpAmount, 50_000n);
  assert.equal(built.unblock.srlpAmount, 50_000n);
  assert.deepEqual({ base: remove.minBaseAmountOut, quote: remove.minQuoteAmountOut }, built.unblock.minOut);
  assert.deepEqual(built.unblock.minOut, { base: 473_218n, quote: 445_498n });

  // An srLP slippage burns its floor; explicit withdrawal floors replace the computed ones.
  await client.buildExitInstructions({ hlpAmount: 10n, minTargetAmountOut: 1n },
    { ...options, srlpSlippageBps: 100, minBaseOut: 5n, minQuoteOut: "6", computeUnitPrice: 9 });
  assert.equal(calls.add[1].minSrlpAmount, 49_500n);
  assert.equal(calls.remove[1].srlpAmount, 49_500n);
  assert.deepEqual([calls.remove[1].minBaseAmountOut, calls.remove[1].minQuoteAmountOut], [5n, 6n]);
});

test("the deposit grows once when the program pairs it short, and the plain exit stays where the pool can pay", async () => {
  const { client, pool, calls, exitBuild, options } = exitClient();
  // The program pairs at 1:1 instead of the reserves' 2:1: quote comes up short.
  client.get.previewAddLiquidity = async (params) => {
    calls.previews.push(params);
    const base = BigInt(params.baseDepositAmount.toString()), quote = BigInt(params.quoteDepositAmount.toString());
    const used = base < quote ? base : quote;
    return { requestedBaseAmount: params.baseDepositAmount, requestedQuoteAmount: params.quoteDepositAmount,
      baseReserveCredit: new BN(used.toString()), quoteReserveCredit: new BN(used.toString()), srlpAmount: new BN(used.toString()) };
  };
  const grown = await client.buildExitInstructions({ hlpAmount: 10n, minTargetAmountOut: 1n }, options);
  // Half the quote need is credited, so both caps double for the second quote.
  assert.deepEqual(calls.previews.map((p) => [p.baseDepositAmount.toString(), p.quoteDepositAmount.toString()]),
    [["500000", "1000000"], ["1000000", "2000000"]]);
  assert.equal(grown.unblock.deposit.quoteReserveCredit.toString(), "1000000");
  // A quote still short after that is refused.
  client.get.previewAddLiquidity = async () => ({ requestedBaseAmount: new BN(1), requestedQuoteAmount: new BN(1),
    baseReserveCredit: new BN(1), quoteReserveCredit: new BN(1), srlpAmount: new BN(1) });
  await assert.rejects(client.buildExitInstructions({ hlpAmount: 10n, minTargetAmountOut: 1n }, options), /raise marginBps/);

  pool.preview.amm.ordinaryBaseReserveNad = atomsNad(1_000_000);
  pool.preview.amm.ordinaryQuoteReserveNad = atomsNad(10_000_000);
  const plain = await client.buildExit({ hlpAmount: 10n, minTargetAmountOut: 1n }, options);
  assert.equal(plain.plan.required, false);
  assert.equal(plain.unblock, undefined);
  assert.deepEqual(plain.instructions, exitBuild.transaction.instructions);
});

test("a bundle over the packet limit needs a lookup table, and a market refusing deposits is not bundled", async () => {
  const { client, state, options } = exitClient();
  const many = Array.from({ length: 40 }, (_, i) => Keypair.fromSeed(new Uint8Array(32).fill(i + 150)).publicKey);
  client.write.addLiquidityInstruction = async () => new TransactionInstruction({ programId: many[0], data: Buffer.alloc(0),
    keys: many.map((pubkey) => ({ pubkey, isSigner: false, isWritable: true })) });
  await assert.rejects(client.buildExit({ hlpAmount: 10n, minTargetAmountOut: 1n }, options), DuskTransactionSizeError);
  const built = await client.buildExitInstructions({ hlpAmount: 10n, minTargetAmountOut: 1n }, options);
  const table = hlpExitLookupTablePlan({ payer: options.payer, recentSlot: 1, instructions: built.instructions });
  const lookup = new AddressLookupTableAccount({ key: table.address,
    state: { deactivationSlot: BigInt("18446744073709551615"), lastExtendedSlot: 1, lastExtendedSlotStartIndex: 0, authority: options.payer, addresses: table.addresses } });
  const v0 = await client.buildExit({ hlpAmount: 10n, minTargetAmountOut: 1n }, { ...options, lookupTables: [lookup] });
  assert.equal(v0.transaction.version, 0);

  state.reduceOnly = true;
  await assert.rejects(client.buildExit({ hlpAmount: 10n, minTargetAmountOut: 1n }, options), /refuses \(reduceOnly\)/);
});
