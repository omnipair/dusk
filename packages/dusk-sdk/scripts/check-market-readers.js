import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { Connection, PublicKey } from "@solana/web3.js";
import {
  assertSupportedLaunchPrice,
  Dusk,
  DuskUnsupportedMarketLayoutError,
  firstDepositQuoteCredit,
  firstDepositQuoteDeposit,
  transferFeeCredit,
  transferFeeNotice,
  MARKET_LAYOUT_VERSION,
  MAX_LAUNCH_PRICE_E18,
  MIN_LAUNCH_PRICE_E18,
  PRICE_DECIMALS,
  PRICE_SCALE,
} from "../dist/index.js";

// The derived fixture holds a complete Market account at the current layout.
// Each case rewrites only its version byte, so every reader sees otherwise
// valid current-format bytes.
const fixture = JSON.parse(
  readFileSync(new URL("./fixtures/virtual-book-batch-layout25.json", import.meta.url))
);
const original = Buffer.from(fixture.result.value.accounts[0].data[0], "base64");
const programId = new PublicKey(fixture.programId);
const marketKey = new PublicKey(fixture.market);
const UNSUPPORTED = [0, MARKET_LAYOUT_VERSION - 1, MARKET_LAYOUT_VERSION + 1, 255];

function setup() {
  const connection = new Connection("http://localhost:8899", "confirmed");
  const dusk = new Dusk({ connection, programId: fixture.programId });
  const layout = dusk.program.coder.accounts.accountLayouts.get("market").layout;
  const current = dusk.program.coder.accounts.decode("market", original);
  const accountAt = (version) => {
    // The account coder's scratch buffer is smaller than a Market, so the
    // layout re-encodes the account over a copy of its own bytes.
    const data = Buffer.from(original);
    layout.encode({ ...current, version }, data, 8);
    return { data, executable: false, owner: programId, lamports: 1_000_000, rentEpoch: 0 };
  };
  const serve = (...versions) => {
    const accounts = versions.map(accountAt);
    connection.getAccountInfo = async () => accounts[0];
    connection.getAccountInfoAndContext = async () => ({
      context: { slot: fixture.result.context.slot },
      value: accounts[0],
    });
    connection.getProgramAccounts = async () =>
      accounts.map((account, index) => ({
        pubkey: index === 0 ? marketKey : PublicKey.unique(),
        account,
      }));
  };
  return { dusk, serve };
}

const unsupported = (version) => (error) => {
  assert.ok(error instanceof DuskUnsupportedMarketLayoutError, String(error));
  assert.equal(error.version, version);
  assert.equal(error.expected, MARKET_LAYOUT_VERSION);
  assert.match(error.message, /Unsupported Dusk market layout/);
  return true;
};

test("typed market reads return markets at the current layout", async () => {
  const { dusk, serve } = setup();
  serve(MARKET_LAYOUT_VERSION);
  assert.equal((await dusk.get.market(marketKey)).version, MARKET_LAYOUT_VERSION);
  assert.equal((await dusk.get.programAccount("market", marketKey)).version, MARKET_LAYOUT_VERSION);
  assert.equal((await dusk.operator.market(marketKey)).version, MARKET_LAYOUT_VERSION);
  const listed = await dusk.get.allMarkets();
  assert.equal(listed.length, 1);
  assert.ok(listed[0].publicKey.equals(marketKey));
  assert.equal(listed[0].account.version, MARKET_LAYOUT_VERSION);
});

test("single, generic and operator market reads reject every other layout", async () => {
  const { dusk, serve } = setup();
  for (const version of UNSUPPORTED) {
    serve(version);
    await assert.rejects(dusk.get.market(marketKey), unsupported(version));
    await assert.rejects(dusk.get.programAccount("market", marketKey), unsupported(version));
    await assert.rejects(dusk.operator.market(marketKey), unsupported(version));
  }
});

test("market listings reject an unsupported layout anywhere in the list", async () => {
  const { dusk, serve } = setup();
  for (const version of UNSUPPORTED) {
    serve(version);
    await assert.rejects(dusk.get.allMarkets(), unsupported(version));
    serve(MARKET_LAYOUT_VERSION, version);
    await assert.rejects(dusk.get.allMarkets(), unsupported(version));
  }
});

test("instruction builders reject a market at another layout before using it", async () => {
  const { dusk, serve } = setup();
  for (const version of UNSUPPORTED) {
    serve(version);
    await assert.rejects(dusk.write.hlpRemainingAccounts(marketKey), unsupported(version));
    await assert.rejects(
      dusk.tranches.fundSeed({ market: marketKey, asset: "base" }),
      unsupported(version)
    );
  }
});

test("raw account reads stay raw", async () => {
  const { dusk, serve } = setup();
  for (const version of UNSUPPORTED) {
    serve(version);
    const raw = await dusk.get.accountInfo(marketKey);
    assert.equal(dusk.program.coder.accounts.decode("market", raw.data).version, version);
  }
});

test("prices carry eighteen decimals and launch from 1e-12 to 1e12", () => {
  assert.equal(PRICE_SCALE, 10n ** 18n);
  assert.equal(PRICE_DECIMALS, 18);
  assert.equal(MIN_LAUNCH_PRICE_E18, 10n ** 6n);
  assert.equal(MAX_LAUNCH_PRICE_E18, 10n ** 30n);
  for (const price of [MIN_LAUNCH_PRICE_E18, PRICE_SCALE, MAX_LAUNCH_PRICE_E18])
    assert.doesNotThrow(() => assertSupportedLaunchPrice(price));
  for (const price of [0n, MIN_LAUNCH_PRICE_E18 - 1n, MAX_LAUNCH_PRICE_E18 + 1n])
    assert.throws(() => assertSupportedLaunchPrice(price), RangeError);
});

test("a first deposit pays the rounded-up quote at the launch price", () => {
  const market = (decimals, priceE18) => ({
    version: MARKET_LAYOUT_VERSION,
    baseSide: { assetDecimals: decimals[0] },
    quoteSide: { assetDecimals: decimals[1] },
    amm: { launchReferencePriceE18: priceE18.toString() },
  });
  // One whole base token at a third of a quote token: 33_333_333.33 atoms.
  assert.equal(firstDepositQuoteCredit(market([6, 8], PRICE_SCALE / 3n), 1_000_000n), 33_333_334n);
  assert.equal(firstDepositQuoteCredit(market([6, 8], 2n * PRICE_SCALE), 1_000_000n), 200_000_000n);
  // 0.5e-9 SOL per token: 2e9 tokens of a six-decimal mint cost one SOL.
  assert.equal(firstDepositQuoteCredit(market([6, 9], 500_000_000n), 2n * 10n ** 15n), 10n ** 9n);
  // Beyond the twelve-decimal amount scale, the amount scale is the larger mint's.
  assert.equal(firstDepositQuoteCredit(market([18, 6], 3_000n * PRICE_SCALE), 10n ** 18n), 3_000_000_000n);
  assert.equal(firstDepositQuoteCredit(market([6, 6], 1n), 1n), 1n);
  assert.throws(() => firstDepositQuoteCredit(market([6, 6], 0n), 1n), /no launch price/);
  assert.throws(() => firstDepositQuoteCredit(market([6, 6], PRICE_SCALE), 0n), RangeError);
  assert.throws(() => firstDepositQuoteCredit({ ...market([6, 6], PRICE_SCALE), version: 23 }, 1n), DuskUnsupportedMarketLayoutError);
});

test("a first deposit sends its quote credit grossed up by the quote transfer fee", () => {
  const market = {
    version: MARKET_LAYOUT_VERSION,
    baseSide: { assetDecimals: 6 },
    quoteSide: { assetDecimals: 8 },
    amm: { launchReferencePriceE18: (PRICE_SCALE / 3n).toString() },
  };
  // Without a fee the deposit is the credit.
  assert.equal(firstDepositQuoteDeposit(market, 1_000_000n), 33_333_334n);
  // A 1% fee: 33_333_334 credit needs 33_670_035 sent, which credits it back.
  const fee = transferFeeNotice({
    olderTransferFee: { epoch: 0n, transferFeeBasisPoints: 100, maximumFee: 10n ** 12n },
    newerTransferFee: { epoch: 0n, transferFeeBasisPoints: 100, maximumFee: 10n ** 12n },
  }, 1n);
  const gross = firstDepositQuoteDeposit(market, 1_000_000n, fee);
  assert.equal(gross, 33_670_035n);
  assert.equal(transferFeeCredit(gross, fee), 33_333_334n);
});
