import assert from "node:assert/strict";
import { test } from "node:test";

import {
  AddressLookupTableAccount,
  ComputeBudgetProgram,
  PACKET_DATA_SIZE,
  PublicKey,
  TransactionMessage,
} from "@solana/web3.js";

import { createLeverageDelegateProgram } from "../dist/delegate.js";
import { NORMALIZED_RATIO_V4, oracleReadAccounts } from "../dist/oracle.js";
import {
  DuskProtectionOrders,
  PROTECTION_ACTION,
  protectionExecutionLookupTablePlan,
} from "../dist/protection.js";
import { DuskTransactionSizeError, serializedTransactionSize } from "../dist/transaction-size.js";
import { DuskWrite } from "../dist/write.js";

const key = (byte) => new PublicKey(new Uint8Array(32).fill(byte));
const owner = key(1);
const keeper = key(59);
const recentBlockhash = key(99).toBase58();
const provider = { connection: { getAccountInfo: async () => null }, publicKey: owner, wallet: { publicKey: owner } };
const program = createLeverageDelegateProgram({ provider });

// A market whose oracle composes two feeds, at the lowest valid policy bounds.
const twoFeedOracle = oracleReadAccounts({
  format: NORMALIZED_RATIO_V4,
  provider: key(70),
  baseAccount: key(61),
  quoteAccount: key(62),
  baseFeedId: new Uint8Array(32).fill(1),
  quoteFeedId: new Uint8Array(32).fill(2),
  lambdaBps: 5_000,
  adjustmentCapNad: 1_100_000_000n,
  maxAgeSeconds: 60,
  maxAgeSlots: 150n,
  maxConfidenceBps: 100,
  maxPublishSkewSeconds: 5,
});
const srlpMint = key(45);
const quoteVaultSrlp = key(48);
// What `hlpRemainingAccounts` reads from a market with a live hLP vault.
const hlpPrefix = [srlpMint, key(60), quoteVaultSrlp].map((pubkey) => ({ pubkey, isSigner: false, isWritable: true }));

// A referred borrower's repayment from the quote hLP vault: the accounts of the
// guided-market LiteSVM case, where the payment vault is the quote reserve and
// the order's hLP srLP account is the quote vault's.
const referredRepayment = {
  protocolFee: { feeRecipient: key(40) },
  order: key(41),
  market: key(2),
  futarchyAuthority: key(42),
  borrowPosition: key(43),
  leveragePosition: null,
  positionOwner: owner,
  baseMint: key(4),
  quoteMint: key(5),
  lpMint: key(44),
  srlpMint,
  baseReserveVault: key(46),
  quoteReserveVault: key(47),
  paymentVault: key(47),
  hlpSrlpAccount: quoteVaultSrlp,
  custodyLpAccount: key(49),
  custodyBaseAccount: key(50),
  custodyQuoteAccount: key(51),
  baseYieldAccount: key(52),
  quoteYieldAccount: key(53),
  ownerBaseAccount: key(54),
  ownerQuoteAccount: key(55),
  keeperPaymentAccount: key(56),
  referralPartner: key(57),
  referralAccrual: key(58),
  keeper,
};
const unreferredRepayment = { ...referredRepayment, referralPartner: null, referralAccrual: null };
const params = { lpAmount: 200_000n, paymentAmount: 500n };

/** Runs `body` with the order and market reads answered offline. */
async function withGuidedHlpMarket(body) {
  const protection = new DuskProtectionOrders(program);
  protection.oracleAccounts = async (_market, remaining) => [...remaining, ...twoFeedOracle];
  const fetchOrder = program.account.protectionOrder.fetch;
  const hlpRemainingAccounts = DuskWrite.prototype.hlpRemainingAccounts;
  program.account.protectionOrder.fetch = async () => ({ action: PROTECTION_ACTION.borrowRepay });
  DuskWrite.prototype.hlpRemainingAccounts = async () => hlpPrefix;
  try {
    return await body(protection);
  } finally {
    program.account.protectionOrder.fetch = fetchOrder;
    DuskWrite.prototype.hlpRemainingAccounts = hlpRemainingAccounts;
  }
}

function activeTable(plan) {
  return new AddressLookupTableAccount({
    key: plan.address,
    state: {
      deactivationSlot: 0xffff_ffff_ffff_ffffn,
      lastExtendedSlot: 1,
      lastExtendedSlotStartIndex: 0,
      authority: keeper,
      addresses: plan.addresses,
    },
  });
}

function assertSameInstructions(actual, expected) {
  assert.equal(actual.length, expected.length);
  actual.forEach((instruction, index) => {
    assert.ok(instruction.programId.equals(expected[index].programId));
    assert.deepEqual(Buffer.from(instruction.data), Buffer.from(expected[index].data));
    assert.deepEqual(
      instruction.keys.map((meta) => [meta.pubkey.toBase58(), meta.isSigner, meta.isWritable]),
      expected[index].keys.map((meta) => [meta.pubkey.toBase58(), meta.isSigner, meta.isWritable])
    );
  });
}

test("a referred hLP repayment on a two-feed guided market overflows a legacy transaction", async () => {
  await withGuidedHlpMarket(async (protection) => {
    const legacy = await protection.executeTransaction(params, referredRepayment);
    legacy.feePayer = keeper;
    legacy.recentBlockhash = recentBlockhash;
    assert.equal(serializedTransactionSize(legacy.compileMessage()), 1_236);
    assert.throws(() => legacy.serialize({ requireAllSignatures: false, verifySignatures: false }),
      /Transaction too large: 1236 > 1232/);
  });
});

test("executeVersionedTransaction fits that repayment into a v0 transaction with the order's lookup table", async () => {
  await withGuidedHlpMarket(async (protection) => {
    const executeInstruction = await protection.executeInstruction(params, referredRepayment);
    const plan = protectionExecutionLookupTablePlan({ payer: keeper, recentSlot: 1, executeInstruction });
    assert.ok(plan.addresses.every((address) => !address.equals(keeper)));
    const table = activeTable(plan);
    const tx = await protection.executeVersionedTransaction(params, referredRepayment,
      { recentBlockhash, lookupTables: [table] });
    assert.equal(tx.version, 0);
    const size = tx.serialize().length;
    assert.equal(size, 342);
    assert.equal(serializedTransactionSize(tx.message), size);
    assert.ok(tx.message.staticAccountKeys[0].equals(keeper));
    assert.equal(tx.message.header.numRequiredSignatures, 1);
    // The same instructions as the legacy transaction, compute budget included.
    const legacy = await protection.executeTransaction(params, referredRepayment);
    const decompiled = TransactionMessage.decompile(tx.message, { addressLookupTableAccounts: [table] });
    assert.ok(decompiled.payerKey.equals(keeper));
    assertSameInstructions(decompiled.instructions, legacy.instructions);

    // A priority fee is one more compute-budget instruction, counted in the size.
    const priced = await protection.executeVersionedTransaction(params, referredRepayment,
      { recentBlockhash, lookupTables: [table], computeUnitPrice: 5_000 });
    assert.equal(priced.serialize().length, 342 + 12);
    const pricedInstructions = TransactionMessage.decompile(priced.message, { addressLookupTableAccounts: [table] }).instructions;
    assertSameInstructions(pricedInstructions,
      [ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 5_000 }), ...legacy.instructions]);
  });
});

test("without a lookup table that repayment is refused with its size", async () => {
  await withGuidedHlpMarket(async (protection) => {
    await assert.rejects(protection.executeVersionedTransaction(params, referredRepayment, { recentBlockhash }),
      (error) => {
        assert.ok(error instanceof DuskTransactionSizeError, String(error));
        // v0 adds a version byte and an empty table list to the legacy 1,236.
        assert.equal(error.size, 1_238);
        assert.equal(error.limit, PACKET_DATA_SIZE);
        return true;
      });
  });
});

test("an execution that fits a legacy transaction stays legacy, with the same instructions", async () => {
  await withGuidedHlpMarket(async (protection) => {
    const executeInstruction = await protection.executeInstruction(params, unreferredRepayment);
    const table = activeTable(protectionExecutionLookupTablePlan({ payer: keeper, recentSlot: 1, executeInstruction }));
    const tx = await protection.executeVersionedTransaction(params, unreferredRepayment,
      { recentBlockhash, lookupTables: [table] });
    assert.equal(tx.version, "legacy");
    const legacy = await protection.executeTransaction(params, unreferredRepayment);
    legacy.feePayer = keeper;
    legacy.recentBlockhash = recentBlockhash;
    const legacySize = legacy.serialize({ requireAllSignatures: false, verifySignatures: false }).length;
    assert.equal(tx.serialize().length, legacySize);
    assert.equal(serializedTransactionSize(tx.message), legacySize);
    assertSameInstructions(TransactionMessage.decompile(tx.message).instructions, legacy.instructions);

  });
});

test("a fee payer other than the keeper adds a signature and a key, which the size counts", async () => {
  await withGuidedHlpMarket(async (protection) => {
    const payer = key(98);
    const legacy = await protection.executeTransaction(params, unreferredRepayment);
    legacy.feePayer = keeper;
    legacy.recentBlockhash = recentBlockhash;
    const keeperPaid = serializedTransactionSize(legacy.compileMessage());
    assert.equal(keeperPaid, 1_172);
    legacy.feePayer = payer;
    const message = legacy.compileMessage();
    assert.equal(message.header.numRequiredSignatures, 2);
    assert.equal(serializedTransactionSize(message), keeperPaid + 64 + 32);
    // Even unreferred, the two-feed repayment then takes 1,268 bytes: it needs the table.
    await assert.rejects(protection.executeVersionedTransaction(params, unreferredRepayment, { recentBlockhash, payer }),
      (error) => error instanceof DuskTransactionSizeError && error.size === 1_270);
    const executeInstruction = await protection.executeInstruction(params, unreferredRepayment);
    const table = activeTable(protectionExecutionLookupTablePlan({ payer, recentSlot: 1, executeInstruction }));
    const tx = await protection.executeVersionedTransaction(params, unreferredRepayment,
      { recentBlockhash, payer, lookupTables: [table] });
    assert.equal(tx.version, 0);
    assert.ok(tx.message.staticAccountKeys[0].equals(payer));
    assert.equal(tx.message.header.numRequiredSignatures, 2);
    assert.equal(serializedTransactionSize(tx.message), tx.serialize().length);
    assert.ok(tx.serialize().length <= PACKET_DATA_SIZE);
  });
});
