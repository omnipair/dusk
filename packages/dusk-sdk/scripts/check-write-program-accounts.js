import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";

import anchor from "@coral-xyz/anchor";
import { TOKEN_2022_PROGRAM_ID, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import { AddressLookupTableAccount, PublicKey, TransactionInstruction } from "@solana/web3.js";
import { marketCreationLookupTablePlan, marketCreationV0Transaction } from "../dist/market-launch.js";

import IDL from "../dist/idl_v2.js";
import { DuskWrite } from "../dist/write.js";
import { COMPUTE_UNIT_LIMITS, computeBudgetInstructions } from "../dist/compute-budget.js";
import { defaultMarketLaunchConfig, MARKET_PARAMS_HASH_DOMAIN } from "../dist/market-bootstrap.js";
import { deriveJuniorCohortAddress, deriveTokenMetadataAddress, TOKEN_METADATA_PROGRAM_ID, MARKET_LAYOUT_VERSION } from "../dist/constants.js";

const key = (byte) => new PublicKey(new Uint8Array(32).fill(byte));
const owner = key(1);
const market = key(2);
const positionId = key(3);
const baseMint = key(4);
const quoteMint = key(5);
const provider = {
  connection: {
    // The mint is Token-2022. A fixed Program<Token> account must still be
    // the legacy program; the handler selects the mint's actual program.
    getAccountInfo: async () => ({ owner: TOKEN_2022_PROGRAM_ID }),
  },
  publicKey: owner,
  wallet: { publicKey: owner },
};
const program = new anchor.Program(IDL, provider);
program.account.market.fetch = async () => ({ version: MARKET_LAYOUT_VERSION, config: { amm: { peakAmplificationNad: 1_000_000_000n } },
  operator: {revenueRecipient:owner,revenueEpoch:new anchor.BN(0)},
  srlpMint: key(7),
  baseSide: { assetMint: baseMint },
  quoteSide: { assetMint: quoteMint },
  baseHlpVault: { srlpVault: key(13), hlpSupply: new anchor.BN(0), residualExposure: new anchor.BN(0), srlpShares: new anchor.BN(0), debtShares: new anchor.BN(0) },
  quoteHlpVault: { srlpVault: key(14), hlpSupply: new anchor.BN(0), residualExposure: new anchor.BN(0), srlpShares: new anchor.BN(0), debtShares: new anchor.BN(0) },
});
program.account.operatorProposal.fetch=async()=>({revenueRecipient:null,nextOperator:null});
const write = new DuskWrite(program);

test("LP metadata correction pins the canonical PDA and makes no financial account writable", async () => {
  const lpMint = key(35), metadata = { name: "USDC hLP", symbol: "hUSDC", uri: "https://example.test/usdc.json" };
  const ix = await write.updateLpMetadataInstruction({ market, operator: owner, lpMint, metadata });
  const decoded = program.coder.instruction.decode(ix.data);
  assert.equal(decoded.name, "updateLpMetadata");
  assert.deepEqual(decoded.data.args, metadata);
  const spec = program.idl.instructions.find(row => row.name === decoded.name);
  const accounts = Object.fromEntries(spec.accounts.map((account, i) => [account.name, ix.keys[i]]));
  assert.equal(accounts.operator.pubkey.toBase58(), owner.toBase58());
  assert.equal(accounts.operator.isSigner, true);
  assert.equal(accounts.market.isWritable, false);
  assert.equal(accounts.lpMint.isWritable, false);
  assert.equal(accounts.tokenMetadataProgram.pubkey.toBase58(), TOKEN_METADATA_PROGRAM_ID.toBase58());
  assert.equal(accounts.tokenMetadata.pubkey.toBase58(), deriveTokenMetadataAddress(lpMint)[0].toBase58());
  assert.deepEqual(ix.keys.filter(key => key.isWritable).map(key => key.pubkey.toBase58()), [accounts.tokenMetadata.pubkey.toBase58()]);
  assert.throws(() => write.updateLpMetadataInstruction({ market, operator: owner, lpMint, metadata: { ...metadata, symbol: "x".repeat(11) } }), /10 bytes/);
});

function creationParams(oracle) {
  const metadata={name:"Omnipair Base hLP",symbol:"hLP",uri:"https://omnipair.fi/metadata/dusk/base-hlp.json"};
  return {payer:owner,baseMint,quoteMint,srlpMint:key(30),baseHlpMint:key(31),quoteHlpMint:key(32),
    teamTreasury:key(33),teamTreasuryWsolAccount:key(34),
    config:defaultMarketLaunchConfig(),oracle,lpMetadata:{srlp:metadata,baseHlp:metadata,quoteHlp:metadata}};
}

test("only a concentrated launch config requires the centre controller", async () => {
  const cpmm = defaultMarketLaunchConfig();
  cpmm.amm = { ...cpmm.amm, peakAmplificationNad: 1_000_000_000n, adjustmentStepNad: 0n };
  assert.ok(await write.initializeMarketInstruction({ ...creationParams(null), config: cpmm }));
  const concentrated = { ...cpmm, amm: { ...cpmm.amm, peakAmplificationNad: 4_000_000_000n } };
  await assert.rejects(write.initializeMarketInstruction({ ...creationParams(null), config: concentrated }),
    /center controller/);
});

test("market creation refuses a settlement divergence outside 1 to 10,000 bps", async () => {
  const config = defaultMarketLaunchConfig();
  assert.ok(await write.initializeMarketInstruction({ ...creationParams(null), config }));
  for (const settlementDivergenceBps of [0, 10_001]) {
    await assert.rejects(
      write.initializeMarketInstruction({ ...creationParams(null), config: { ...config, settlementDivergenceBps } }),
      /settlementDivergenceBps must be 1 to 10,000/);
  }
});

test("market initialization defaults to native and accepts an explicit null oracle", async () => {
  for (const oracle of [undefined,null]) {
    const ix=await write.initializeMarketInstruction(creationParams(oracle));
    const decoded=program.coder.instruction.decode(ix.data);
    assert.equal(decoded.name,"initializeMarket");
    assert.equal(decoded.data.args.oracle,null);
    assert.equal(decoded.data.args.bootstrapPriceE18.toString(),"0");
    // The market address seed is bound to the payer and creation arguments.
    const paramsHash=await write.marketParamsHashFor(creationParams(oracle));
    assert.deepEqual([...ix.data.subarray(8,40)],[...paramsHash]);
    assert.notDeepEqual([...paramsHash],[...await write.marketParamsHashFor({...creationParams(oracle),payer:key(35)})]);
    await assert.rejects(write.initializeMarketInstruction({...creationParams(oracle),paramsHash:Array(32).fill(1)}),/paramsHash does not match/);
    assert.ok(await write.initializeMarketInstruction({...creationParams(oracle),paramsHash}));
    const initialize = program.idl.instructions.find(instruction => instruction.name === "initializeMarket");
    const accounts = Object.fromEntries(initialize.accounts.map((account, i) => [account.name, ix.keys[i].pubkey]));
    delete accounts.market;
    const resolved = await program.methods.initializeMarket(decoded.data.args).accountsPartial(accounts).instruction();
    assert.deepEqual(resolved.keys, ix.keys);
  }
  assert.equal(program.idl.instructions.some(ix=>ix.name==="configureInitialOracle"),false);
});

test("guided creation cannot supply a second, independent opening price", async () => {
  const oracle={format:1,provider:key(40),baseAccount:key(41),quoteAccount:PublicKey.default,
    baseFeedId:Array(32).fill(1),quoteFeedId:Array(32).fill(0),lambdaBps:3500,
    adjustmentCapNad:"1250000000",maxAgeSeconds:30,maxAgeSlots:"75",maxConfidenceBps:100,maxPublishSkewSeconds:0};
  await assert.rejects(write.initializeMarketInstruction({...creationParams(oracle),bootstrapPriceE18:10n**18n}),
    /derive the initial price from the feed/);
  const guided=await write.initializeMarketInstruction(creationParams(oracle));
  assert.equal(program.coder.instruction.decode(guided.data).data.args.bootstrapPriceE18.toString(),"0");
  const native=await write.initializeMarketInstruction({...creationParams(null),bootstrapPriceE18:10n**18n});
  assert.equal(program.coder.instruction.decode(native.data).data.args.bootstrapPriceE18.toString(),"1000000000000000000");
});

test("a bootstrap price must be a supported launch price, 1e-12 to 1e12 quote per base", async () => {
  for (const price of [10n**6n, 10n**30n]) {
    const ix=await write.initializeMarketInstruction({...creationParams(null),bootstrapPriceE18:price});
    assert.equal(program.coder.instruction.decode(ix.data).data.args.bootstrapPriceE18.toString(),price.toString());
  }
  for (const price of [1n, 10n**6n-1n, 10n**30n+1n]) {
    await assert.rejects(write.initializeMarketInstruction({...creationParams(null),bootstrapPriceE18:price}),
      /bootstrapPriceE18 must be from 1e-12 to 1e12/);
  }
});

test("the market params hash covers the bootstrap price as 16 little-endian bytes", async () => {
  // The program hashes the Borsh bytes of every creation argument from the
  // config to the launch fee offset, which are the instruction's own argument
  // bytes between the params hash and the LP metadata.
  const price=(1n<<64n)+7n;
  const params={...creationParams(null),bootstrapPriceE18:price};
  const ix=await write.initializeMarketInstruction(params);
  assert.equal(program.coder.instruction.decode(ix.data).data.args.bootstrapPriceE18.toString(),price.toString());
  const metadata=Object.values(params.lpMetadata).map(value=>program.coder.types.encode("initializeLpMetadataArgs",value));
  const hashed=ix.data.subarray(40,ix.data.length-metadata.reduce((total,bytes)=>total+bytes.length,0));
  const priceBytes=Buffer.alloc(16);
  priceBytes.writeBigUInt64LE(price&((1n<<64n)-1n));
  priceBytes.writeBigUInt64LE(price>>64n,8);
  assert.deepEqual([...hashed.subarray(hashed.length-18,hashed.length-2)],[...priceBytes]);
  const expected=createHash("sha256").update(Buffer.from(MARKET_PARAMS_HASH_DOMAIN)).update(owner.toBuffer()).update(hashed).digest();
  assert.deepEqual([...await write.marketParamsHashFor(params)],[...expected]);
  assert.deepEqual([...ix.data.subarray(8,40)],[...expected]);
  assert.notDeepEqual([...await write.marketParamsHashFor({...params,bootstrapPriceE18:price+(1n<<120n)})],[...expected]);
});

test("Token-2022 write helpers keep the fixed legacy Token account", async () => {
  const common = { market, owner, positionId, assetMint: baseMint, ownerAssetAccount: key(6) };
  const srlp = {
    market,
    owner,
    baseMint,
    quoteMint,
    srlpMint: key(7),
    ownerBaseAccount: key(8),
    ownerQuoteAccount: key(9),
    ownerSrlpAccount: key(10),
  };
  const builds = [
    ["depositCollateral", () => write.depositCollateralInstruction({ ...common, depositAmount: 100n })],
    ["withdrawCollateral", () => write.withdrawCollateralInstruction({
      ...common, withdrawAmount: 1n, minAssetAmountOut: 0n, minLiquidationCfBps: 0,
    })],
    ["repay", () => write.repayInstruction({
      market, owner, positionId, debtAssetMint: baseMint, collateralAssetMint: quoteMint,
      ownerDebtAccount: key(11), repayAmount: 10n,
    })],
    ["addLiquidity", () => write.addLiquidityInstruction({
      ...srlp, baseDepositAmount: 100n, quoteDepositAmount: 100n, minSrlpAmount: 0n,
    })],
    ["removeLiquidity", () => write.removeLiquidityInstruction({
      ...srlp, srlpAmount: 1n, minBaseAmountOut: 0n, minQuoteAmountOut: 0n,
    })],
  ];
  for (const [name, build] of builds) {
    const instruction = await build();
    const accounts = program.idl.instructions.find((candidate) => candidate.name === name).accounts;
    const tokenIndex = accounts.findIndex((account) => account.name === "tokenProgram");
    const token2022Index = accounts.findIndex((account) => account.name === "token2022Program");
    assert.ok(tokenIndex >= 0 && token2022Index >= 0, name);
    assert.equal(accounts[tokenIndex].address, TOKEN_PROGRAM_ID.toBase58(), name);
    assert.ok(instruction.keys[tokenIndex].pubkey.equals(TOKEN_PROGRAM_ID), name);
    assert.ok(instruction.keys[token2022Index].pubkey.equals(TOKEN_2022_PROGRAM_ID), name);
  }
});

test("beside hLP vaults srLP entries, exits and their preview take the vaults' srLP accounts first", async () => {
  const srlp = {
    market, owner, baseMint, quoteMint, srlpMint: key(7),
    ownerBaseAccount: key(8), ownerQuoteAccount: key(9), ownerSrlpAccount: key(10),
  };
  const hookAccount = { pubkey: key(20), isSigner: false, isWritable: false };
  const fetch = program.account.market.fetch;
  const vaults = await fetch();
  try {
    for (const live of [false, true]) {
      program.account.market.fetch = async () => ({ ...vaults, baseHlpVault: { ...vaults.baseHlpVault, hlpSupply: new anchor.BN(live ? 5 : 0) } });
      const prefix = live ? [key(7), key(13), key(14)] : [];
      const builds = [
        await write.addLiquidityInstruction({ ...srlp, baseDepositAmount: 100n, quoteDepositAmount: 100n, minSrlpAmount: 0n, remainingAccounts: [hookAccount] }),
        await write.removeLiquidityInstruction({ ...srlp, srlpAmount: 1n, minBaseAmountOut: 0n, minQuoteAmountOut: 0n, remainingAccounts: [hookAccount] }),
      ];
      for (const instruction of builds) {
        const name = program.coder.instruction.decode(instruction.data).name;
        const fixed = program.idl.instructions.find((candidate) => candidate.name === name).accounts.length;
        const remaining = instruction.keys.slice(fixed).map((meta) => meta.pubkey.toBase58());
        assert.deepEqual(remaining, [...prefix, key(20)].map((k) => k.toBase58()), name);
      }
    }
  } finally {
    program.account.market.fetch = fetch;
  }
});

test("operator execution needs no LP governance, balance or voting accounts", async () => {
  const {DuskOperator}=await import("../dist/operator-client.js");
  const result=await new DuskOperator(program).execute({market,proposal:key(12)});
  const accounts=program.idl.instructions.find(ix=>ix.name==="executeOperatorChange").accounts;
  assert.deepEqual(accounts.map(account=>account.name),["market","futarchyAuthority","proposal","acceptingOperator","previousRevenue","eventAuthority","program"]);
  assert(result.instruction.keys[0].pubkey.equals(market));
  assert.equal(result.transaction.instructions.length,2);
});

const policy = (lambdaBps = 2500) => ({
  format: 1, provider: key(20), baseAccount: key(21), quoteAccount: PublicKey.default,
  baseFeedId: Array(32).fill(1), quoteFeedId: Array(32).fill(0), lambdaBps,
  adjustmentCapNad: new anchor.BN(2_000_000_000), maxAgeSeconds: 60,
  maxAgeSlots: new anchor.BN(100), maxConfidenceBps: 100, maxPublishSkewSeconds: 0,
});

test("trusted Pyth catalog checks the ordered mints and every feed id", async () => {
  const { PYTH_RECEIVER_PROGRAM } = await import("../dist/oracle.js");
  const direct = { ...policy(), format: 3, provider: PYTH_RECEIVER_PROGRAM };
  const ratio = { ...direct, format: 2, quoteAccount: key(22), quoteFeedId: Array(32).fill(2), maxPublishSkewSeconds: 3 };
  const pair = { baseMint, quoteMint, baseFeedId: direct.baseFeedId };
  const feeds = { ...pair, quoteFeedId: ratio.quoteFeedId };
  const create = (oracle, ...pythCatalog) => write.initializeMarketInstruction({ ...creationParams(oracle), pythCatalog });
  assert.ok(await create(direct, pair));
  assert.ok(await create(ratio, feeds));
  await assert.rejects(create(direct), /Unverified Pyth/);
  await assert.rejects(create(direct, { ...pair, baseMint: quoteMint, quoteMint: baseMint }), /Unverified Pyth/);
  await assert.rejects(create(direct, feeds), /Unverified Pyth/);
  await assert.rejects(create(ratio, pair), /Unverified Pyth/);
  await assert.rejects(create(ratio, { ...feeds, quoteFeedId: Array(32).fill(3) }), /Unverified Pyth/);
});

test("oracle policy wire encoding matches Anchor and rejects ambiguous feed identities", async () => {
  const { encodeOraclePolicy, oraclePolicy, oracleReadAccounts, oracleUsesTwoFeeds, PYTH_RECEIVER_PROGRAM } = await import("../dist/oracle.js");
  for (const input of [policy(), {...policy(), format: 2, provider: PYTH_RECEIVER_PROGRAM,
    quoteAccount: key(22), quoteFeedId: Array(32).fill(2), maxPublishSkewSeconds: 3},
    {...policy(), format:3, provider:PYTH_RECEIVER_PROGRAM},
    {...policy(), format:4, quoteAccount:key(22),quoteFeedId:Array(32).fill(2),maxPublishSkewSeconds:3}]) {
    const ix = await write.initializeMarketInstruction(creationParams(input));
    const decoded=program.coder.instruction.decode(ix.data);
    assert.deepEqual(program.coder.types.encode("oraclePolicy",decoded.data.args.oracle), Buffer.from(encodeOraclePolicy(input)));
    assert.deepEqual(oracleReadAccounts(input).map(meta => meta.pubkey.toBase58()),
      [input.baseAccount, ...(oracleUsesTwoFeeds(input.format) ? [input.quoteAccount] : [])].map(key => key.toBase58()));
    assert.ok(oracleReadAccounts(input).every(meta => !meta.isWritable && !meta.isSigner));
  }
  assert.throws(() => oraclePolicy({...policy(), lambdaBps: 10_000}));
  assert.throws(() => oraclePolicy({...policy(), lambdaBps: 65_535}));
  for (const adjustmentCapNad of [0,999_999_999,1_000_000_000])
    assert.throws(() => oraclePolicy({...policy(), adjustmentCapNad}));
  assert.equal(oraclePolicy({...policy(),lambdaBps:9999,adjustmentCapNad:3_000_000_000}).lambdaBps,9999);
  assert.throws(() => oraclePolicy({...policy(), baseFeedId: [1]}));
  assert.deepEqual(oracleReadAccounts(policy(0)), []);
  assert.throws(() => oraclePolicy({...policy(),format:3}));
  assert.throws(() => oraclePolicy({...policy(),format:3,provider:PYTH_RECEIVER_PROGRAM,quoteAccount:key(22)}));
  assert.throws(() => oraclePolicy({...policy(),format:4}));
  assert.throws(() => oraclePolicy({...policy(),format:5}));
});

test("positive-weight previews append feeds after caller accounts and transaction budgets precede execution", async () => {
  const client = new anchor.Program(IDL, provider);
  const writer = new DuskWrite(client);
  client.account.market.fetch = async () => ({ version: MARKET_LAYOUT_VERSION,oracle: {policy: policy()}});
  const accounts = {market, futarchyAuthority: key(23), assetInMint: baseMint, assetOutMint: quoteMint};
  const remainingAccounts = [{pubkey:key(24), isSigner:false, isWritable:true}];
  const ix = await writer.instruction("previewSwap", {exactAssetIn: new anchor.BN(100)}, {accounts, remainingAccounts});
  assert.deepEqual(ix.keys.slice(-2).map(meta => meta.pubkey.toBase58()), [key(24),key(21)].map(key => key.toBase58()));
  const tx = await writer.transaction("previewSwap", {exactAssetIn: new anchor.BN(100)}, {accounts, remainingAccounts});
  assert.equal(tx.instructions.length, 3);
  assert.deepEqual(tx.instructions.slice(0,2).map(ix => ix.data[0]), [1,2]);
  assert.deepEqual(tx.instructions[2].data, ix.data);
  client.account.market.fetch = async () => ({ version: MARKET_LAYOUT_VERSION,oracle: {policy: policy(0)}});
  const native = await writer.transaction("previewSwap", {exactAssetIn: new anchor.BN(100)}, {accounts, remainingAccounts});
  assert.equal(native.instructions.length, 1);
  assert.equal(native.instructions[0].keys.at(-1).pubkey.toBase58(), key(24).toBase58());
});

test("transaction helpers and generic builds over oracle-reading instructions carry the feed and budget", async () => {
  const state = await program.account.market.fetch();
  for (const lambdaBps of [2500, 0]) {
    const client = new anchor.Program(IDL, provider);
    client.account.market.fetch = async () => ({ ...state, oracle: { policy: policy(lambdaBps) },
      config: { amm: { peakAmplificationNad: new anchor.BN(1_000_000_000), adjustmentStepNad: new anchor.BN(1_000_000) } } });
    const writer = new DuskWrite(client);
    const lending = { market, owner, positionId, assetMint: baseMint, ownerAssetAccount: key(6) };
    const srlp = { market, owner, baseMint, quoteMint, srlpMint: key(7),
      ownerBaseAccount: key(8), ownerQuoteAccount: key(9), ownerSrlpAccount: key(10) };
    const trancheAccounts = { market, owner, seniorMint: key(7), juniorMint: key(26), ownerSenior: key(10),
      ownerJunior: key(27), exit: key(28), seniorBaseYield: key(29), seniorQuoteYield: key(30),
      juniorBaseYield: key(31), juniorQuoteYield: key(32), token2022Program: TOKEN_2022_PROGRAM_ID };
    const cancel = await writer.transaction("convertTranche", { cancelExit: {} }, { accounts: trancheAccounts });
    assert.equal(cancel.instructions.length, 1);
    assert.ok(!cancel.instructions[0].keys.some(meta => meta.pubkey.equals(key(21))));
    const conversion = await writer.transaction("convertTranche", [{ convertExit: { minimumSenior: 1n } }], { accounts: trancheAccounts });
    const transactions = await Promise.all([
      writer.depositCollateralTransaction({ ...lending, depositAmount: 100n }),
      writer.withdrawCollateralTransaction({ ...lending, withdrawAmount: 1n, minAssetAmountOut: 0n, minLiquidationCfBps: 0 }),
      writer.repayTransaction({ market, owner, positionId, debtAssetMint: baseMint, collateralAssetMint: quoteMint,
        ownerDebtAccount: key(11), repayAmount: 10n }),
      writer.addLiquidityTransaction({ ...srlp, baseDepositAmount: 100n, quoteDepositAmount: 100n, minSrlpAmount: 0n }),
      writer.removeLiquidityTransaction({ ...srlp, srlpAmount: 1n, minBaseAmountOut: 0n, minQuoteAmountOut: 0n }),
    ]);
    for (const tx of [conversion, ...transactions]) {
      const action = tx.instructions.at(-1);
      assert.ok(action.programId.equals(client.programId));
      assert.equal(action.keys.some(meta => meta.pubkey.equals(key(21))), lambdaBps > 0);
      // A positive weight needs the heap frame and unit limit ahead of the
      // action; a native market only the limit, and a conversion neither.
      assert.deepEqual(tx.instructions.slice(0, -1).map(ix => ix.data[0]),
        lambdaBps > 0 ? [1, 2] : tx === conversion ? [] : [2]);
      if (lambdaBps > 0) {
        assert.equal(tx.instructions[0].data.readUInt32LE(1), 256 * 1024);
        assert.equal(tx.instructions[1].data.readUInt32LE(1), 1_400_000);
      }
    }
    // compound_junior_seed binds the current oracle, so the generic builder
    // must append its feed like every other oracle-reading instruction.
    const seed = await writer.instruction("compoundJuniorSeed", undefined, { accounts: { market, juniorMint: key(26) } });
    assert.equal(seed.keys.some(meta => meta.pubkey.equals(key(21))), lambdaBps > 0);
  }
});

test("generic junior initialization includes the market oracle when replacing a cohort", async () => {
  const client = new anchor.Program(IDL, provider);
  client.account.market.fetch = async () => ({ version: MARKET_LAYOUT_VERSION, oracle: { policy: policy() } });
  const writer = new DuskWrite(client);
  for (const previousCohort of [null, key(30)]) {
    const accounts = { market, payer: owner, juniorMint: key(26), cohort: key(27), tokenMetadata: key(28),
      srlpTokenMetadata: key(29), previousCohort };
    const tx = await writer.transaction("initializeJunior", { generation: previousCohort ? 1n : 0n }, { accounts });
    assert.equal(tx.instructions.at(-1).keys.some(meta => meta.pubkey.equals(key(21))), previousCohort !== null);
    assert.deepEqual(tx.instructions.slice(0, -1).map(ix => ix.data[0]), previousCohort ? [1, 2] : []);
  }
});

test("every transaction that can pass the default compute limit leads with one sized to its market", async () => {
  const state = await program.account.market.fetch();
  const srlp = { market, owner, baseMint, quoteMint, srlpMint: key(7),
    ownerBaseAccount: key(8), ownerQuoteAccount: key(9), ownerSrlpAccount: key(10) };
  const lending = { market, owner, positionId };
  const leverage = { market, owner, positionOwner: owner, positionId, debtAsset: "quote", debtMint: quoteMint,
    collateralMint: baseMint, ownerDebtAccount: key(9) };
  const vault = (current, hlpSupply) => ({ ...current, hlpSupply: new anchor.BN(hlpSupply), residualExposure: new anchor.BN(0) });
  for (const [shape, amplification, hlpSupply] of [
    ["cpmm", 1_000_000_000, 0], ["cpmmHlp", 1_000_000_000, 1], ["concentrated", 4_000_000_000, 0], ["concentratedHlp", 4_000_000_000, 1],
  ]) {
    const client = new anchor.Program(IDL, provider);
    client.account.market.fetch = async () => ({ ...state, oracle: { policy: policy(0) },
      config: { amm: { peakAmplificationNad: new anchor.BN(amplification) } },
      baseHlpVault: vault(state.baseHlpVault, 0), quoteHlpVault: vault(state.quoteHlpVault, hlpSupply) });
    const writer = new DuskWrite(client);
    const swapAccounts = { trader: owner, assetInMint: baseMint, assetOutMint: quoteMint, reserveInVault: key(11), reserveOutVault: key(12),
      traderAssetInAccount: key(8), traderAssetOutAccount: key(9), futarchyAuthority: key(13), tokenProgram: key(14), token2022Program: key(15) };
    const amounts = { exactAssetIn: 1n, minAssetOut: 1n };
    const referral = { payer: owner, referrer: key(34), market, debtMint: quoteMint };
    const opening = { positionId, debtAsset: "quote", marginAmount: 1n, multiplierBps: 20_000n, minCollateralOut: 1n };
    const change = { ...leverage, debtAmount: 1n, minCollateralOut: 1n };
    for (const [action, transactions] of Object.entries({
      swap: [
        writer.swapTransaction(amounts, { market, accounts: swapAccounts }),
        writer.buildSwapTransaction({ market, trader: owner, assetInMint: baseMint, assetOutMint: quoteMint, ...amounts }),
        writer.transaction("swap", amounts, { accounts: { market, ...swapAccounts } }),
      ],
      liquidity: [
        writer.addLiquidityTransaction({ ...srlp, baseDepositAmount: 100n, quoteDepositAmount: 100n, minSrlpAmount: 0n }),
        writer.removeLiquidityTransaction({ ...srlp, srlpAmount: 1n, minBaseAmountOut: 0n, minQuoteAmountOut: 0n }),
      ],
      lending: [
        writer.depositCollateralTransaction({ ...lending, assetMint: baseMint, ownerAssetAccount: key(6), depositAmount: 100n }),
        writer.buildBorrowTransaction({ ...lending, debtAssetMint: quoteMint, collateralAssetMint: baseMint, borrowAmount: 1n, minDebtAmountOut: 1n }),
        writer.repayLeverageTransaction({ ...leverage, amount: 1n }),
        writer.referredBorrow({ borrowAmount: 1n, minDebtAmountOut: 1n }, { ...referral, accounts: { futarchyAuthority: key(13), owner,
          debtAssetMint: quoteMint, collateralAssetMint: baseMint, reserveVault: key(12), ownerDebtAccount: key(9), borrowPosition: key(16),
          tokenProgram: key(14), token2022Program: key(15) } }).then(built => built.transaction),
      ],
      leverage: [
        writer.buildOpenLeverageTransaction({ ...leverage, marginAmount: 1n, multiplierBps: 20_000, minCollateralOut: 1n }),
        writer.addToLeverageTransaction({ ...change, marginAmount: 1n }),
        writer.increaseLeverageTransaction(change),
        writer.decreaseLeverageTransaction({ ...leverage, collateralAmount: 1n, minRepayOut: 0n }),
        writer.closeLeverageTransaction({ ...leverage, minAmountOut: 0n }),
        writer.referredOpenLeverage(opening, { ...referral, accounts: { owner, payer: owner, futarchyAuthority: key(13),
          leveragePosition: key(16), debtMint: quoteMint, collateralMint: baseMint, debtReserveVault: key(12), collateralReserveVault: key(11),
          leverageCollateralVault: key(17), ownerDebtAccount: key(9), tokenProgram: key(14), token2022Program: key(15) } }).then(built => built.transaction),
      ],
    })) {
      for (const tx of await Promise.all(transactions)) {
        const budgets = tx.instructions.filter(ix => ix.programId.equals(anchor.web3.ComputeBudgetProgram.programId));
        assert.deepEqual(tx.instructions.slice(0, budgets.length), budgets);
        // A leverage trade can come close to the default heap.
        assert.deepEqual(budgets.map(ix => ix.data[0]), action === "leverage" ? [1, 2] : [2], `${action} on ${shape}`);
        if (action === "leverage") assert.equal(budgets[0].data.readUInt32LE(1), 256 * 1024);
        assert.equal(budgets.at(-1).data.readUInt32LE(1), COMPUTE_UNIT_LIMITS[action][shape], `${action} on ${shape}`);
      }
    }
    // A bare instruction carries no budget; the helper builds the same one.
    assert.equal((await writer.swapInstruction(amounts, { market, accounts: swapAccounts })).data[0] === 2, false);
    const [limit, ...rest] = computeBudgetInstructions("swap", await client.account.market.fetch());
    assert.equal(rest.length, 0);
    assert.equal(limit.data.readUInt32LE(1), COMPUTE_UNIT_LIMITS.swap[shape]);
  }
  // An oracle-guided market keeps its heap frame and the transaction maximum.
  const oracle = computeBudgetInstructions("swap", { ...state, oracle: { policy: policy() } });
  assert.deepEqual(oracle.map(ix => ix.data[0]), [1, 2]);
  assert.equal(oracle[1].data.readUInt32LE(1), 1_400_000);
});

test("hLP liquidity actions preserve a caller-supplied oracle policy", async () => {
  const client = new anchor.Program(IDL, provider);
  const writer = new DuskWrite(client);
  const action = new TransactionInstruction({programId:client.programId,keys:[],data:Buffer.alloc(0)});
  writer.initializeYieldAccountsInstruction = async () => action;
  writer.instruction = async (name, _args, options) => {
    assert.equal(name,"depositSingleSided");
    assert.ok(options.accounts.oppositeHlpMint.equals(key(26)));
    assert.deepEqual(options.oraclePolicy,policy());
    // Exactly the program's three-account hLP prefix leads the list.
    assert.deepEqual(options.remainingAccounts.slice(0, 3).map(x => x.pubkey.toBase58()), [7, 13, 14].map(x => key(x).toBase58()));
    assert.ok(!options.remainingAccounts.some(x => [17, 18].some(k => x.pubkey.equals(key(k)))));
    return action;
  };
  client.account.market.fetch = async () => { throw new Error("explicit snapshot and policy must avoid a market fetch"); };
  const result = await writer.depositSingleSided({}, {
    payer:owner,owner,market,targetHlpMint:key(25),baseMint,quoteMint,
    accounts:{},oraclePolicy:policy(),marketSnapshot: {
      srlpMint:key(7),
      baseSide:{assetMint:baseMint,hlpMint:key(25),reserveVault:key(17)},
      quoteSide:{assetMint:quoteMint,hlpMint:key(26),reserveVault:key(18)},
      baseHlpVault:{srlpVault:key(13),hlpSupply:new anchor.BN(0),residualExposure:new anchor.BN(0)},
      quoteHlpVault:{srlpVault:key(14),hlpSupply:new anchor.BN(0),residualExposure:new anchor.BN(0)},
    },
  });
  assert.equal(result.actionInstruction,action);
  assert.deepEqual(result.transaction.instructions.slice(0, 2).map(ix => ix.data[0]), [1, 2]);
  assert.equal(result.transaction.instructions[0].data.readUInt32LE(1), 256 * 1024);
  assert.equal(result.transaction.instructions[1].data.readUInt32LE(1), 1_400_000);
});

test("operator execution reads and budgets only the immutable market oracle", async () => {
  const {DuskOperator}=await import("../dist/operator-client.js");
  for(const current of [0,2500]) {
    const client=new anchor.Program(IDL,provider);
    client.account.market.fetch=async()=>({ version: MARKET_LAYOUT_VERSION,oracle:{policy:policy(current)},operator:{revenueRecipient:owner,revenueEpoch:new anchor.BN(0)},
      baseSide:{assetMint:key(30)},quoteSide:{assetMint:key(31)}});
    client.account.operatorProposal.fetch=async()=>({revenueRecipient:null,nextOperator:null});
    const result=await new DuskOperator(client).execute({market,proposal:key(12)});
    assert.equal(result.transaction.instructions.length,current>0?3:2);
    assert.deepEqual(result.transaction.instructions.at(-1).data,result.instruction.data);
    assert.equal(result.instruction.keys.some(meta=>meta.pubkey.equals(key(21))),current>0);
  }
});

test("oracle-selected creation fits a versioned transaction and rejects oversized metadata", async () => {
  const input=creationParams(policy());
  const ix=await write.initializeMarketInstruction(input);
  const plan=marketCreationLookupTablePlan({payer:owner,recentSlot:100,initializeMarketInstruction:ix});
  const lookupTable=new AddressLookupTableAccount({key:plan.address,state:{
    deactivationSlot:0xffff_ffff_ffff_ffffn,lastExtendedSlot:100,lastExtendedSlotStartIndex:0,
    authority:owner,addresses:plan.addresses,
  }});
  const build=initializeMarketInstruction=>marketCreationV0Transaction({payer:owner,recentBlockhash:key(40).toBase58(),
    initializeMarketInstruction,lookupTable});
  assert.ok(build(ix).serialize().length<=1232);
  // Large enough to exceed Solana's packet limit while remaining below
  // Anchor's fixed 1,000-byte instruction-coder scratch buffer.
  const large={name:"n".repeat(32),symbol:"s".repeat(10),uri:"https://"+"u".repeat(110)};
  const oversized=await write.initializeMarketInstruction({...input,lpMetadata:{srlp:large,baseHlp:large,quoteHlp:large}});
  assert.throws(()=>build(oversized),/market creation exceeds transaction size/);
});

test("junior hook setup names the junior cohort, which a retired generation resolves through", async () => {
  const lpMint = key(41);
  const junior = await write.initializeLpTransferHookInstruction({ payer: owner, market, lpMint, tokenKind: "junior" });
  const cohort = junior.keys.at(-1);
  assert.equal(cohort.pubkey.toBase58(), deriveJuniorCohortAddress(market, lpMint, program.programId)[0].toBase58());
  assert.equal(cohort.isWritable, false);
  const srlp = await write.initializeLpTransferHookInstruction({ payer: owner, market, lpMint, tokenKind: "srlp" });
  assert.equal(srlp.keys.length, junior.keys.length - 1);
});
