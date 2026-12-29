import assert from "node:assert/strict";
import { test } from "node:test";
import { RISK_RATE_DEFAULTS, riskCoverageSignalNad } from "../dist/risk-pricing.js";
import { deriveJuniorMintAddress, deriveJuniorExitAddress, MARKET_LAYOUT_VERSION } from "../dist/constants.js";
import { PublicKey } from "@solana/web3.js";
import anchor from "@coral-xyz/anchor";
import IDL from "../dist/idl_v2.js";
import { DuskTranches } from "../dist/tranche-client.js";

test("tranche builders encode a fresh junior amount and a standalone cancellation", async () => {
  const key = byte => new PublicKey(new Uint8Array(32).fill(byte));
  const program = new anchor.Program(IDL, { publicKey: key(1), connection: {}, wallet: { publicKey: key(1) } });
  program.account.market.fetch = async () => ({ version: MARKET_LAYOUT_VERSION, srlpMint: key(2), juniorMint: key(3), baseSide: { assetMint: key(4) }, quoteSide: { assetMint: key(5) } });
  const tranches = new DuskTranches(program);
  const request = await tranches.convert({ market: key(6), owner: key(1), action: { kind: "requestExit", juniorAmount: 12_345n } });
  const decoded = program.coder.instruction.decode(request.instructions.at(-1).data);
  assert.deepEqual(Object.keys(decoded.data.action.requestExit), ["juniorAmount"]);
  assert.equal(decoded.data.action.requestExit.juniorAmount.toString(), "12345");
  const cancel = await tranches.convert({ market: key(6), owner: key(1), action: { kind: "cancelExit" } });
  assert.deepEqual(program.coder.instruction.decode(cancel.instructions.at(-1).data).data.action, { cancelExit: {} });
});

test("coverage signal distinguishes capital conversion, borrowing and senior cash movement", () => {
  const signal = (junior, debt, cash) => riskCoverageSignalNad(BigInt(junior), BigInt(debt), BigInt(debt), BigInt(cash));
  assert.equal(signal(20, 80, 20), 50_000_000n);
  assert.equal(signal(30, 80, 20), 75_000_000n);
  assert.equal(signal(10, 80, 20), 25_000_000n);
  assert.equal(signal(20, 90, 10), 22_222_222n);
  assert.equal(signal(20, 70, 30), 85_714_285n);
  assert.equal(signal(20, 80, 40), 83_325_000n);
  assert.equal(signal(20, 80, 10), 27_775_000n);
});

test("both assets share one junior budget while using their own cash constraint", () => {
  assert.equal(riskCoverageSignalNad(20n, 100n, 80n, 20n), 40_000_000n);
  assert.equal(riskCoverageSignalNad(20n, 100n, 20n, 80n), 160_000_000n);
  assert.equal(riskCoverageSignalNad(0n, 100n, 80n, 20n), 0n);
  assert.equal(riskCoverageSignalNad(20n, 100n, 80n, 0n), 0n);
  assert.equal(riskCoverageSignalNad(20n, 100n, 0n, 100n), null);
  assert.throws(() => riskCoverageSignalNad(20n, 0n, 1n, 1n));
  assert.throws(() => riskCoverageSignalNad(-1n, 100n, 80n, 20n));
});

test("hLP consumes shared junior coverage while utilization measures public borrowing", () => {
  // The lending preview reports 400 total debt: 25 public and 375 funding.
  assert.equal(riskCoverageSignalNad(20n, 400n, 400n, 100n, 375n), 40_000_000n);
  assert.equal(riskCoverageSignalNad(20n, 400n, 400n, 100n, 400n), 50_000_000n);
  assert.equal(riskCoverageSignalNad(20n, 400n, 400n, 0n, 400n), 50_000_000n);
  assert.throws(() => riskCoverageSignalNad(20n, 400n, 10n, 100n, 11n));
});

test("creation defaults retain the approved half-life and explicit uncapped rate", () => {
  assert.equal(RISK_RATE_DEFAULTS.halfLifeMs, 1_209_600_000);
  assert.equal(RISK_RATE_DEFAULTS.lowerSignalNad, 50_000_000);
  assert.equal(RISK_RATE_DEFAULTS.upperSignalNad, 62_500_000);
  assert.equal(RISK_RATE_DEFAULTS.lowerUtilizationBps, 7_500);
  assert.equal(RISK_RATE_DEFAULTS.upperUtilizationBps, 8_000);
  assert.equal(RISK_RATE_DEFAULTS.initialAprNad, 40_000_000);
  assert.equal("minimumAprNad" in RISK_RATE_DEFAULTS, false);
  assert.equal("maximumAprNad" in RISK_RATE_DEFAULTS, false);
});

test("the junior rollover builder archives exactly what the program archives", async () => {
  const key = byte => new PublicKey(new Uint8Array(32).fill(byte));
  const program = new anchor.Program(IDL, { publicKey: key(1), connection: {}, wallet: { publicKey: key(1) } });
  const tranches = new DuskTranches(program);
  const refused = "Current junior capital exceeds the archive threshold";
  // [backing, receipts, srLP supply, padding, archivable] from
  // `TrancheCapital::archivable`: the 0.1% rule at any
  // backing, the u64 receipt-price rule, a generation that meets neither, and
  // a seed-padded opening, whose rule counts from its opening price.
  for (const [backing, receipts, supply, padding, archivable] of [
    [1_000n, 1_000_000_000n, 1_000_000_000_000_000n, 0, true],
    [5_000_000n, 10_000_000_000_000n, 1_000_000_000_000_000n, 0, true],
    [2_000n, 3_000_000_000n, 10_000_000_000_000_000n, 0, true],
    [10_000_000_000_000_000n, 1_000_000_000_000_000_000n, 200_000_000_000_000_000n, 0, true],
    [10_000_000_000_000_000n, 1_000_000_000_000_000_000n, 100_000_000_000_000_000n, 0, false],
    [1_000_000_000_000_001n, 1_000_000_000_000_001_000n, 100_000_000_000_000_002n, 999, false],
    [1_000_000_000n, 1_000_000_000_000_001_000n, 100_000_000_000_000_002n, 999, true],
    [1_000_000_000_000n, 100_000_000_000_000_000n, 1_000_000_000_000_000_000n, 999, true],
  ]) {
    program.account.market.fetch = async () => ({
      version: MARKET_LAYOUT_VERSION, srlpMint: key(2), juniorMint: key(3),
      baseSide: { assetMint: key(4), shares: { srlpSupply: new anchor.BN(supply.toString()) } },
      quoteSide: { assetMint: key(5) },
      tranches: {
        juniorReserveShares: new anchor.BN(backing.toString()),
        juniorReceiptSupply: new anchor.BN(receipts.toString()),
        openingReceiptPadding: padding, generation: new anchor.BN(0),
      },
      oracle: { policy: { lambdaBps: 0 } },
    });
    const build = tranches.initialize({ market: key(6), payer: key(1) });
    if (archivable) {
      await build.catch(error => assert.notEqual(error.message, refused));
    } else {
      await assert.rejects(build, { message: refused });
    }
  }
});

test("junior generations cannot share addresses", () => {
  const market = new PublicKey(new Uint8Array(32).fill(21));
  const owner = new PublicKey(new Uint8Array(32).fill(22));
  const [first] = deriveJuniorMintAddress(market, 0n);
  const [second] = deriveJuniorMintAddress(market, 1n);
  assert(!first.equals(second));
  assert(!deriveJuniorExitAddress(market, owner, first)[0].equals(deriveJuniorExitAddress(market, owner, second)[0]));
});

test("beside hLP vaults the seed compound and the junior archive take the vaults' srLP accounts first", async () => {
  const key = byte => new PublicKey(new Uint8Array(32).fill(byte));
  const program = new anchor.Program(IDL, { publicKey: key(1), connection: {}, wallet: { publicKey: key(1) } });
  const vault = (supply, srlpVault) => ({ hlpSupply: new anchor.BN(supply), residualExposure: new anchor.BN(0), srlpVault });
  const market = (hlp) => ({
    version: MARKET_LAYOUT_VERSION, srlpMint: key(2), juniorMint: key(3),
    baseSide: { assetMint: key(4), shares: { srlpSupply: new anchor.BN(1_000_000) } },
    quoteSide: { assetMint: key(5) },
    baseHlpVault: vault(hlp ? 10 : 0, key(7)), quoteHlpVault: vault(0, key(8)),
    tranches: { juniorReserveShares: new anchor.BN(1_000), juniorReceiptSupply: new anchor.BN(1_000_000_000), openingReceiptPadding: 0, generation: new anchor.BN(0) },
    config: { amm: { peakAmplificationNad: new anchor.BN(1_000_000_000) } },
    oracle: { policy: { lambdaBps: 0 } },
  });
  const tranches = new DuskTranches(program);
  const prefix = [key(2), key(7), key(8)];
  for (const hlp of [true, false]) {
    program.account.market.fetch = async () => market(hlp);
    const compound = await tranches.compoundSeed({ market: key(6) });
    const remaining = compound.instruction.keys.slice(-(hlp ? 4 : 0) || compound.instruction.keys.length).map(meta => meta.pubkey);
    if (hlp) {
      // The prefix, then the Token-2022 program the rebuild's mints and burns use.
      assert.deepEqual(remaining.slice(0, 3).map(String), prefix.map(String));
      assert.equal(remaining[3].toBase58(), "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
    } else {
      assert.ok(!compound.instruction.keys.some(meta => meta.pubkey.equals(key(7))));
    }
    const archive = await tranches.initialize({ market: key(6), payer: key(1) });
    const initialize = archive.instructions.find(ix => ix.programId.equals(program.programId) && ix.keys.some(meta => meta.pubkey.equals(key(6))));
    assert.equal(initialize.keys.slice(-3).every((meta, i) => meta.pubkey.equals(prefix[i])), hlp);
    // The archive takes an exit's compute budget.
    assert.equal(archive.instructions[0].programId.toBase58(), "ComputeBudget111111111111111111111111111111");
  }
});
