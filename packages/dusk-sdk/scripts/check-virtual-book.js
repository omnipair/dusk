import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import * as anchor from "@coral-xyz/anchor";
import { Connection, PublicKey, VersionedTransaction } from "@solana/web3.js";
import {
  ACCOUNT_SIZE,
  AccountType,
  ExtensionType,
  getMintLen,
  TOKEN_2022_PROGRAM_ID,
  TransferFeeConfigLayout,
} from "@solana/spl-token";
import {
  Dusk,
  IDL,
  MARKET_LAYOUT_VERSION,
  decodeDuskVirtualBookBatch,
  decodePreviewSwapReturnData,
  combineVirtualBookBatches,
  marketAmountDecimals,
  projectDuskVirtualBook,
  projectDuskVirtualBookCurve,
  virtualCurvePoint,
} from "../dist/index.js";
const BN = Reflect.get(anchor, "BN") ?? Reflect.get(anchor, "default").BN;
const fixture = JSON.parse(
  readFileSync(new URL("./fixtures/virtual-book-batch-layout24.json", import.meta.url))
);
// The derived fixture is already encoded with the current account/return schema.
// Its original network capture remains a separate provenance artifact.
assert.equal(MARKET_LAYOUT_VERSION, Number(IDL.constants.find(({ name }) => name === "MARKET_LAYOUT_VERSION").value));
const slot = fixture.result.context.slot;
const prefix = `Program return: ${fixture.programId} `;
const previews = fixture.result.value.logs
  .filter((line) => line.startsWith(prefix))
  .map((line) => decodePreviewSwapReturnData([line.slice(prefix.length), "base64"]));
const requests = previews.map((preview) => ({
  side: "bids",
  amount: BigInt(preview.exactAssetIn.toString()),
}));
function setup() {
  const connection = new Connection("http://localhost:8899", "confirmed");
  const dusk = new Dusk({ connection, programId: fixture.programId });
  const account = dusk.program.coder.accounts.decode(
    "market",
    Buffer.from(fixture.result.value.accounts[0].data[0], "base64")
  );
  const snapshot = {
    market: fixture.market,
    programId: fixture.programId,
    account,
    slot,
    observedAt: 1000,
  };
  const response = () => structuredClone(fixture.result);
  const decode = (result = response(), inputs = requests) =>
    decodeDuskVirtualBookBatch(dusk.program, snapshot, inputs, result, slot);
  return { dusk, connection, snapshot, response, decode };
}
const close = (actual, expected, tolerance = 1e-8) =>
  assert.ok(Math.abs(actual - expected) < tolerance, `${actual} != ${expected}`);

test("saved devnet batch preserves ordered cumulative inputs and program fees", () => {
  const { decode } = setup();
  const result = decode();
  assert.equal(result.quotes.length, 4);
  assert.deepEqual(
    result.quotes.map((row) => row.preview.exactAssetIn.toString()),
    requests.map((row) => row.amount.toString())
  );
  assert.equal(result.quotes[0].preview.totalFeeDebit.toString(), "1471");
  assert.ok(result.quotes.every((row) => row.outputTransferFee === 0n));
});
for (const [name, alter] of [
  [
    "return program",
    (r) => {
      r.value.returnData.programId = PublicKey.default.toBase58();
    },
  ],
  [
    "old bank",
    (r) => {
      r.context.slot--;
    },
  ],
  [
    "program error",
    (r) => {
      r.value.err = { InstructionError: [2, { Custom: 6000 }] };
    },
  ],
  [
    "truncated logs",
    (r) => {
      r.value.logs = [];
    },
  ],
  [
    "market owner",
    (r) => {
      r.value.accounts[0].owner = PublicKey.default.toBase58();
    },
  ],
  [
    "mint owner",
    (r) => {
      r.value.accounts[1].owner = fixture.programId;
    },
  ],
  [
    "clock",
    (r) => {
      r.value.accounts[4].data[0] = Buffer.alloc(40).toString("base64");
    },
  ],
  [
    "noncanonical encoding",
    (r) => {
      r.value.accounts[0].data[0] += "!";
    },
  ],
])
  test(`batch rejects invalid ${name}`, () => {
    const h = setup(),
      response = h.response();
    alter(response);
    assert.throws(() => h.decode(response));
  });
test("batch verifies amount, side, and client program identity", () => {
  const h = setup();
  assert.throws(
    () => h.decode(h.response(), [{ ...requests[0], amount: 1n }, ...requests.slice(1)]),
    /request/
  );
  assert.throws(
    () => h.decode(h.response(), [{ ...requests[0], side: "asks" }, ...requests.slice(1)]),
    /request/
  );
  assert.throws(
    () =>
      decodeDuskVirtualBookBatch(
        h.dusk.program,
        { ...h.snapshot, programId: PublicKey.default.toBase58() },
        requests,
        h.response(),
        slot
      ),
    /mismatch/
  );
});
test("output transfer fees use the simulated epoch exactly once, including maximum fee", () => {
  const h = setup(),
    response = h.response(),
    epoch = h.decode().epoch;
  const data = Buffer.alloc(getMintLen([ExtensionType.TransferFeeConfig]));
  Buffer.from(response.value.accounts[2].data[0], "base64").copy(data, 0, 0, 82);
  data[ACCOUNT_SIZE] = AccountType.Mint;
  data.writeUInt16LE(ExtensionType.TransferFeeConfig, ACCOUNT_SIZE + 1);
  data.writeUInt16LE(TransferFeeConfigLayout.span, ACCOUNT_SIZE + 3);
  TransferFeeConfigLayout.encode(
    {
      transferFeeConfigAuthority: PublicKey.default,
      withdrawWithheldAuthority: PublicKey.default,
      withheldAmount: 0n,
      olderTransferFee: { epoch: 0n, transferFeeBasisPoints: 100, maximumFee: 999999n },
      newerTransferFee: { epoch, transferFeeBasisPoints: 200, maximumFee: 30000n },
    },
    data,
    ACCOUNT_SIZE + 5
  );
  response.value.accounts[2].data[0] = data.toString("base64");
  response.value.accounts[2].owner = TOKEN_2022_PROGRAM_ID.toBase58();
  const result = h.decode(response);
  assert.equal(result.quotes[0].outputTransferFee, 10171n);
  assert.equal(result.quotes[3].outputTransferFee, 30000n);
  assert.equal(result.quotes[0].preview.amountOut.toString(), "508550");
});
test("public batch method uses one unsigned RPC simulation with ordered accounts and slot floor", async (t) => {
  const h = setup();
  const simulate = t.mock.method(h.connection, "simulateTransaction", async (tx, options) => {
    assert.ok(tx instanceof VersionedTransaction);
    assert.ok(tx.signatures.every((signature) => signature.every((byte) => byte === 0)));
    assert.equal(tx.message.compiledInstructions.length, 6);
    assert.equal(options.minContextSlot, slot);
    assert.equal(options.sigVerify, false);
    assert.equal(options.replaceRecentBlockhash, true);
    assert.equal(options.accounts.addresses.length, 5);
    assert.equal(options.accounts.addresses[0], fixture.market);
    return h.response();
  });
  const start = Date.now();
  const result = await h.dusk.get.previewVirtualBookBatch(h.snapshot, requests);
  assert.equal(simulate.mock.callCount(), 1);
  assert.equal(result.slot, slot);
  assert.ok(result.observedAt >= start && result.observedAt <= Date.now());
  assert.equal(result.quotes.length, 4);
  await assert.rejects(h.dusk.get.previewVirtualBookBatch(h.snapshot, []), /one to four/);
  await assert.rejects(
    h.dusk.get.previewVirtualBookBatch(h.snapshot, [...requests, requests[0]]),
    /one to four/
  );
});
for (const kind of ["state", "epoch", "slot spread", "old slot", "start price"])
  test(`combining batches rejects ${kind} changes`, () => {
    const h = setup(),
      first = h.decode(),
      second = h.decode();
    if (kind === "state") second.state += "changed";
    if (kind === "epoch") second.epoch++;
    if (kind === "slot spread") second.slot += 9;
    if (kind === "old slot") second.slot--;
    if (kind === "start price") second.quotes[0].preview.startPriceE18 = new BN(1);
    assert.throws(() => combineVirtualBookBatches(h.snapshot, 10, 1, [first, second]), /changed/);
  });
test("combining decoded batches accepts identical clocks", () => {
  const h = setup();
  const first = h.decode(), second = h.decode();
  const combined = combineVirtualBookBatches(h.snapshot, 10, 1, [first, second]);
  assert.equal(combined.quotes.bids.length, first.quotes.length + second.quotes.length);
  assert.equal(combined.quotes.asks.length, 0);
});
// The same saved batch observed on a later confirmed bank: only Clock moves.
function laterClock(h, { slots = 0, seconds = 0, epochs = 0 } = {}) {
  const response = h.response();
  const clock = Buffer.from(response.value.accounts[4].data[0], "base64");
  response.context.slot += slots;
  clock.writeBigUInt64LE(BigInt(response.context.slot), 0);
  clock.writeBigUInt64LE(clock.readBigUInt64LE(16) + BigInt(epochs), 16);
  clock.writeBigInt64LE(clock.readBigInt64LE(32) + BigInt(seconds), 32);
  response.value.accounts[4].data[0] = clock.toString("base64");
  return h.decode(response);
}
const setQuotes = (batch, field, value) =>
  batch.quotes.forEach((row) => (row.preview[field] = new BN(value)));
const combine = (h, batches) => combineVirtualBookBatches(h.snapshot, 10, 1, batches);
test("combining accepts batches whose Clocks differ by up to eight slots", () => {
  const h = setup();
  const first = h.decode();
  for (const slots of [1, 4, 8]) {
    const combined = combine(h, [first, laterClock(h, { slots, seconds: Math.ceil(slots / 2) })]);
    assert.equal(combined.firstQuoteSlot, slot);
    assert.equal(combined.slot, slot + slots);
    assert.equal(combined.quotes.bids.length, 2 * first.quotes.length);
  }
  // Order does not matter: the newest bank may answer first.
  assert.equal(combine(h, [laterClock(h, { slots: 3, seconds: 1 }), first]).firstQuoteSlot, slot);
});
test("combining refuses Clocks more than eight slots apart", () => {
  const h = setup();
  assert.throws(() => combine(h, [h.decode(), laterClock(h, { slots: 9, seconds: 4 })]), /changed/);
});
for (const [index, name] of ["market", "base mint", "quote mint", "futarchy authority"].entries())
  test(`combining refuses any ${name} byte difference, even across Clocks`, () => {
    const h = setup(),
      response = h.response();
    const data = Buffer.from(response.value.accounts[index].data[0], "base64");
    if (index === 0) {
      // A state-only market field that the identity checks do not read.
      const coder = h.dusk.program.coder.accounts;
      const market = coder.decode("market", data);
      market.amm.volatilityAccumulatorNad = market.amm.volatilityAccumulatorNad.addn(1);
      coder.accountLayouts.get("market").layout.encode(market, data, 8);
    } else data[data.length - 1] ^= 1;
    response.value.accounts[index].data[0] = data.toString("base64");
    const changed = h.decode(response);
    assert.notEqual(changed.state, h.decode().state);
    assert.throws(() => combine(h, [h.decode(), changed]), /changed/);
    assert.throws(() => combine(h, [laterClock(h, { slots: 1 }), changed]), /changed/);
  });
test("combining refuses an epoch change within the slot spread", () => {
  const h = setup();
  const next = laterClock(h, { slots: 1, epochs: 1 });
  assert.equal(next.epoch, h.decode().epoch + 1n);
  assert.throws(() => combine(h, [h.decode(), next]), /changed/);
});
test("combining refuses moved Clocks during a concentration ramp", () => {
  const h = setup();
  const first = h.decode();
  first.market.amm.concentrationRamp.active = true;
  assert.doesNotThrow(() => combine(h, [first, h.decode()]));
  assert.throws(() => combine(h, [first, laterClock(h, { slots: 1 })]), /changed/);
});
test("combining refuses moved timestamps inside a launch fee or size window", () => {
  const h = setup();
  const timestamp = h.decode().unixTimestamp;
  for (const window of [
    { launchFeeDecayMode: 1, launchFeeDurationSeconds: new BN(1) },
    { launchMarketPriceStepBps: 100, launchFeeDurationSeconds: new BN(1) },
    { launchRateLimitAsset: 1, launchRateLimitDurationSeconds: new BN(1) },
  ]) {
    const first = h.decode();
    Object.assign(first.market.config.amm, window);
    // The window ends one second after the saved timestamp.
    first.market.config.startTime = new BN(timestamp.toString());
    assert.throws(() => combine(h, [first, laterClock(h, { slots: 2, seconds: 1 })]), /changed/);
    // Launch fees read only the timestamp, so slot-only moves still combine.
    assert.doesNotThrow(() => combine(h, [first, laterClock(h, { slots: 2 })]));
    first.market.config.startTime = new BN((timestamp - 1n).toString());
    assert.doesNotThrow(() => combine(h, [first, laterClock(h, { slots: 2, seconds: 1 })]));
  }
});
test("combining bounds Clock-driven start price drift at one part per million", () => {
  const h = setup();
  const first = h.decode();
  const start = BigInt(first.quotes[0].preview.startPriceE18.toString());
  const tolerance = start / 1_000_000n;
  assert.ok(tolerance > 0n);
  const later = laterClock(h, { slots: 2, seconds: 1 });
  setQuotes(later, "startPriceE18", (start + tolerance).toString());
  assert.equal(combine(h, [first, later]).mid, Number(start) / 1e18);
  setQuotes(later, "startPriceE18", (start + tolerance + 1n).toString());
  assert.throws(() => combine(h, [first, later]), /price changed/);
});
test("combining refuses a recentre between batches", () => {
  const h = setup();
  const later = laterClock(h, { slots: 1 });
  setQuotes(later, "centerPriceE18", "1000000000000000001");
  assert.throws(() => combine(h, [h.decode(), later]), /price changed/);
});
test("combining bounds volatility surcharge drift at one part per million", () => {
  const h = setup();
  const first = h.decode(),
    later = laterClock(h, { slots: 3, seconds: 1 });
  // A 0.1% surcharge at volatility 1e8 tolerates a 1e5 decay: 1e-3 * 1e-3.
  setQuotes(first, "volatilityFeeRateNad", "1000000");
  setQuotes(first, "decayedVolatilityNad", "100000000");
  setQuotes(later, "volatilityFeeRateNad", "999000");
  setQuotes(later, "decayedVolatilityNad", "99900000");
  assert.doesNotThrow(() => combine(h, [first, later]));
  setQuotes(later, "decayedVolatilityNad", "99899999");
  assert.throws(() => combine(h, [first, later]), /price changed/);
  // Without a surcharge, decayed volatility has no price effect.
  setQuotes(first, "volatilityFeeRateNad", "0");
  setQuotes(later, "volatilityFeeRateNad", "0");
  assert.doesNotThrow(() => combine(h, [first, later]));
});
function quote(input, output, surcharge, outputTransferFee = 0n) {
  return {
    slot,
    outputTransferFee,
    preview: {
      ...previews[0],
      exactAssetIn: new BN(input),
      amountOut: new BN(output),
      totalFeeRateNad: new BN(10_000_000 + surcharge),
      divergenceFeeRateNad: new BN(surcharge),
      volatilityFeeRateNad: new BN(0),
    },
  };
}
function book(bids, asks = []) {
  return {
    ...setup().snapshot,
    groupingBps: 10,
    firstQuoteSlot: slot,
    mid: 1,
    quotes: { bids, asks },
  };
}
test("marginal depth reflects nonlinear surcharge without charging cumulative trades twice", () => {
  const value = projectDuskVirtualBook(book([quote(100e6, 98e6, 0), quote(200e6, 180e6, 70e6)]));
  close(value.bids[0].price, 0.98);
  close(value.bids[1].price, 0.82);
  close(value.bids[1].averagePrice, 0.9);
  close(value.bids[1].impactPercent, 10);
  assert.equal(value.bids[1].feePercent, 8);
  assert.equal(value.bids[1].surchargePercent, 7);
  close(
    value.bids.reduce((sum, row) => sum + row.price * row.size, 0),
    180
  );
});
test("asks use net base received and refuse fabricated positive extra depth", () => {
  const value = projectDuskVirtualBook(
    book([], [quote(100e6, 99e6, 0, 1_000_000n), quote(200e6, 182e6, 70e6, 2_000_000n)])
  );
  assert.equal(value.asks[0].total, 98);
  assert.equal(value.asks[1].total, 180);
  close(value.asks[1].price, 100 / 82);
  const data = book([quote(1e6, 990e6, 0), quote(2e6, 990e6, 0)]);
  data.account.quoteSide.assetDecimals = 9;
  const limited = projectDuskVirtualBook(data);
  assert.equal(limited.bids.length, 1);
  close(limited.bids[0].price, 0.99);
  assert.equal(projectDuskVirtualBook(null), null);
});
function curve(concentrated = false) {
  // Liquidity is a market amount, counted at the twelve-decimal minimum;
  // prices and square-root prices are both at PRICE_SCALE (1e18).
  const SQRT_SCALE = 1_000_000_000_000_000_000n,
    UNIT = 1_000_000_000_000n,
    tail = 100n * UNIT;
  const layers = concentrated
    ? [
        { liquidity: 450n * UNIT, lower: 950_000_000_000_000_000n, upper: 1_050_000_000_000_000_000n },
        { liquidity: 450n * UNIT, lower: 800_000_000_000_000_000n, upper: 1_200_000_000_000_000_000n },
      ]
    : [];
  const point = virtualCurvePoint(tail, layers, SQRT_SCALE);
  const snapshot = setup().snapshot;
  snapshot.account.baseSide.assetDecimals = 6;
  snapshot.account.quoteSide.assetDecimals = 9;
  snapshot.account.amm.concentratedCurveCache = {
    mathRevision: 1,
    tailLiquidity: new BN(tail.toString()),
    concentratedLiquidity: new BN((concentrated ? 900n * UNIT : 0n).toString()),
    fadeWidthBps: concentrated ? 1500 : 0,
    coreLowerSqrtPriceE18: new BN("950000000000000000"),
    coreUpperSqrtPriceE18: new BN("1050000000000000000"),
    outerLowerSqrtPriceE18: new BN("800000000000000000"),
    outerUpperSqrtPriceE18: new BN("1200000000000000000"),
  };
  snapshot.preview = {
    amm: {
      ordinaryBaseReserveNad: new BN(point.base.toString()),
      ordinaryQuoteReserveNad: new BN(point.quote.toString()),
      centerPriceE18: new BN("1000000000000000000"),
    },
    base: { cashReserve: new BN(1_000_000_000) },
    quote: { cashReserve: new BN("1000000000000") },
  };
  return snapshot;
}
test("curve matches analytical CPMM and concentration across range boundaries", () => {
  const plain = projectDuskVirtualBookCurve(curve(), 100, 50),
    concentrated = projectDuskVirtualBookCurve(curve(true), 100, 50);
  close(plain.asks[5].total, 100 - 100 / Math.sqrt(1.01 ** 6), 1e-5);
  close(plain.bids[5].averagePrice, Math.sqrt(1.01 ** -6), 1e-5);
  close(concentrated.asks[0].size / plain.asks[0].size, 10, 1e-4);
  close(concentrated.asks[49].size, plain.asks[49].size, 1e-7);
  close(concentrated.bids[49].size, plain.bids[49].size, 1e-7);
});
test("markets at any other layout are rejected rather than read at the current scale", () => {
  // Earlier layouts share the account bytes but stored amounts at another
  // scale, so every reader refuses them instead of reinterpreting them.
  for (const version of [0, MARKET_LAYOUT_VERSION - 1, MARKET_LAYOUT_VERSION + 1]) {
    const snapshot = curve(true);
    snapshot.account.version = version;
    assert.throws(() => marketAmountDecimals(snapshot.account), /Unsupported Dusk market layout/);
    assert.throws(() => projectDuskVirtualBookCurve(snapshot, 100, 50), /Unsupported Dusk market layout/);
    const h = setup(),
      response = h.response();
    // The account coder's scratch buffer is smaller than a Market, so the
    // layout re-encodes the account over its own bytes.
    const data = Buffer.from(response.value.accounts[0].data[0], "base64");
    h.dusk.program.coder.accounts.accountLayouts.get("market").layout.encode({ ...h.snapshot.account, version }, data, 8);
    response.value.accounts[0].data[0] = data.toString("base64");
    assert.throws(() => h.decode(response), /identity changed/);
  }
  assert.equal(marketAmountDecimals(curve().account), 12);
});
test("curve caps output cash and rejects incompatible math or reserve state", () => {
  const limited = curve();
  limited.preview.base.cashReserve = new BN(500_000);
  limited.preview.quote.cashReserve = new BN(0);
  const value = projectDuskVirtualBookCurve(limited, 100);
  assert.equal(value.bids.length, 0);
  close(value.asks.at(-1).total, 0.5, 1e-6);
  const bad = curve(true);
  bad.account.amm.concentratedCurveCache.mathRevision = 2;
  assert.throws(() => projectDuskVirtualBookCurve(bad), /revision/);
  bad.account.amm.concentratedCurveCache.mathRevision = 1;
  bad.preview.amm.ordinaryQuoteReserveNad = new BN(1);
  assert.throws(() => projectDuskVirtualBookCurve(bad), /reserves/);
  assert.throws(() => projectDuskVirtualBookCurve(curve(), 0), /grouping/);
});

test("CPMM samples current reserves after accumulated rounding changes the cached invariant", () => {
  const snapshot = curve();
  // Public devnet market 45qXCmfQrDxTDYc1k7Xu65Qo3kYHRYUkYmiCQKLvPBhL,
  // previewMarket simulation at slot 501310482, captured 2026-09-20. Its curve
  // amounts are restated at the twelve-decimal minimum; cash stays raw.
  snapshot.account.amm.concentratedCurveCache.tailLiquidity = new BN("1000000004042000");
  snapshot.preview.amm.ordinaryBaseReserveNad = new BN("977147409571000");
  snapshot.preview.amm.ordinaryQuoteReserveNad = new BN("1023397532586000");
  snapshot.preview.base.cashReserve = new BN("1177142099");
  snapshot.account.quoteSide.assetDecimals = 6;
  snapshot.preview.quote.cashReserve = new BN("1232858326");
  const value = projectDuskVirtualBookCurve(snapshot, 10);
  const base = 977.147409571, quote = 1023.397532586;
  close(value.mid, quote / base);
  assert.equal(value.bids.length, 12);
  assert.equal(value.asks.length, 12);
  // Rows end on the grid through the centre (1 here), not at steps from the
  // mid, so each ratio is a grid price over the mid.
  const k = Math.log(quote / base) / Math.log(1.001);
  const ask = (i) => 1.001 ** (Math.floor(k + 0.1) + 1 + i) / (quote / base);
  const bid = (i) => 1.001 ** (Math.ceil(k - 0.1) - 1 - i) / (quote / base);
  for (const [i, row] of value.asks.entries()) {
    close(row.total, base * (1 - 1 / Math.sqrt(ask(i))), 2e-6);
    close(row.quoteTotal, quote * (Math.sqrt(ask(i)) - 1), 2e-6);
  }
  for (const [i, row] of value.bids.entries()) {
    close(row.total, base * (1 / Math.sqrt(bid(i)) - 1), 2e-6);
    close(row.quoteTotal, quote * (1 - Math.sqrt(bid(i))), 2e-6);
  }
  assert.ok(value.asks[0].size < value.asks[1].size * 0.9, "top ask is a partial band");
  snapshot.account.amm.concentratedCurveCache.tailLiquidity = new BN("900000000000000");
  assert.deepEqual(projectDuskVirtualBookCurve(snapshot, 10), value);
});

test("a low-price CPMM matches its reserves within one square-root step", () => {
  // Mainnet market Bruf5jNidVgj6PffZjQFDj31qhNPs5fBT39kt6Thww7V (SELAT/SOL),
  // previewMarket simulation at slot 477629561, captured 2026-12-05, when the
  // center was stored as 2 whole nad. At 1.94e-9 the square root was 44,062.04
  // on a 1e9 coordinate, so the anchor at 44,063 sat 22 ppm of quote above the
  // reserves: past a 10 ppm tolerance around it alone. On the 1e18 coordinate
  // one step is under a billionth.
  const snapshot = curve();
  snapshot.account.baseSide.assetDecimals = 9;
  snapshot.account.quoteSide.assetDecimals = 9;
  snapshot.account.amm.concentratedCurveCache.tailLiquidity = new BN("9252228357177457");
  snapshot.preview.amm.ordinaryBaseReserveNad = new BN("209981845009287947000");
  snapshot.preview.amm.ordinaryQuoteReserveNad = new BN("407672068000");
  snapshot.preview.amm.centerPriceE18 = new BN("2000000000");
  snapshot.preview.base.cashReserve = new BN("196351395548269863");
  snapshot.preview.quote.cashReserve = new BN("397632308");
  const price = 407672068000 / 209981845009287947000;
  for (const grouping of [10, 100]) {
    const value = projectDuskVirtualBookCurve(snapshot, grouping);
    close(value.mid / price, 1, 5e-5);
    assert.equal(value.bids.length, 12);
    assert.equal(value.asks.length, 12);
  }
});

test("reserves off the curve by more than 10 ppm are still refused at ordinary prices", () => {
  const snapshot = curve(true);
  const quote = BigInt(snapshot.preview.amm.ordinaryQuoteReserveNad.toString());
  snapshot.preview.amm.ordinaryQuoteReserveNad = new BN((quote + quote / 200_000n).toString());
  assert.doesNotThrow(() => projectDuskVirtualBookCurve(snapshot, 10));
  for (const moved of [quote + quote / 50_000n, quote - quote / 50_000n]) {
    snapshot.preview.amm.ordinaryQuoteReserveNad = new BN(moved.toString());
    assert.throws(() => projectDuskVirtualBookCurve(snapshot, 10), /reserves/);
  }
});

test("the native start price sets the mid, below one nad as well", () => {
  // Whole-nad prices floored SELAT/SOL at 1.94e-9 to 1e-9, which drew the mid
  // 48% low and every row near 95% impact. At eighteen decimals the native
  // start price is exact, whatever mid the reserves sampled.
  const h = setup(),
    batch = h.decode();
  setQuotes(batch, "startPriceE18", "1940000000");
  assert.equal(combineVirtualBookBatches(h.snapshot, 10, 2.5e-9, [batch]).mid, 1.94e-9);
  // The lowest launch price, 1e-12, still resolves one part per million.
  setQuotes(batch, "startPriceE18", "1000001");
  assert.equal(combineVirtualBookBatches(h.snapshot, 10, 1e-12, [batch]).mid, 1.000001e-12);
});

/** The concentrated fixture after a trade that ends at `ratio` times the
 * starting price: same cache and centre, reserves moved along the curve. */
function traded(ratio) {
  const UNIT = 1_000_000_000_000n;
  const layers = [
    { liquidity: 450n * UNIT, lower: 950_000_000_000_000_000n, upper: 1_050_000_000_000_000_000n },
    { liquidity: 450n * UNIT, lower: 800_000_000_000_000_000n, upper: 1_200_000_000_000_000_000n },
  ];
  const end = virtualCurvePoint(100n * UNIT, layers, BigInt(Math.round(Math.sqrt(ratio) * 1e18)));
  const snapshot = curve(true);
  snapshot.preview.amm.ordinaryBaseReserveNad = new BN(end.base.toString());
  snapshot.preview.amm.ordinaryQuoteReserveNad = new BN(end.quote.toString());
  return snapshot;
}
test("a trade inside the top band trims that row and leaves every deeper row in place", () => {
  const before = projectDuskVirtualBookCurve(curve(true), 10);
  // A sell 40% of the way through the first 10 bps bid band.
  const after = projectDuskVirtualBookCurve(traded(1.001 ** -0.4), 10);
  const sold = after.bids[0].total - before.bids[0].total;
  assert.ok(after.mid < before.mid * (1 - 3e-4), "the trade moved the price");
  assert.ok(after.mid > before.bids[0].price, "the trade stayed inside the top band");
  assert.ok(sold < 0 && -sold < before.bids[0].size);
  close(after.bids[0].price, before.bids[0].price, 1e-12);
  for (let i = 1; i < before.bids.length; i++) {
    close(after.bids[i].price, before.bids[i].price, 1e-12);
    close(after.bids[i].size, before.bids[i].size, 1e-9);
    close(after.bids[i].quoteSize, before.bids[i].quoteSize, 1e-9);
  }
  // The band the sell crossed reopens as a partial ask above it.
  close(after.asks[0].price, before.mid, 1e-9);
  for (let i = 0; i < before.asks.length - 1; i++) {
    close(after.asks[i + 1].price, before.asks[i].price, 1e-12);
    close(after.asks[i + 1].size, before.asks[i].size, 1e-9);
  }
});
test("a price just inside a grid line folds the sliver into the next row", () => {
  const book = projectDuskVirtualBookCurve(traded(1.001 ** 0.05), 10);
  close(book.bids[0].price, 1.001 ** -1, 1e-9);
  close(book.bids[1].price, 1.001 ** -2, 1e-9);
  close(book.asks[0].price, 1.001, 1e-9);
});
test("a centre move rebuilds every row on the new grid", () => {
  const snapshot = curve(true);
  snapshot.preview.amm.centerPriceE18 = new BN("1000500000000000000");
  const book = projectDuskVirtualBookCurve(snapshot, 10);
  for (const [i, row] of book.bids.entries()) close(row.price, 1.0005 * 1.001 ** (-1 - i), 1e-9);
  for (const [i, row] of book.asks.entries()) close(row.price, 1.0005 * 1.001 ** i, 1e-9);
  snapshot.preview.amm.centerPriceE18 = new BN(0);
  assert.throws(() => projectDuskVirtualBookCurve(snapshot, 10), /centre/);
});

test("full curve sampling batches both directions and retains original observation age", async (t) => {
  const h = setup(),
    snapshot = curve();
  snapshot.account.quoteSide.assetDecimals = h.snapshot.account.quoteSide.assetDecimals;
  const sent = [];
  t.mock.method(h.connection, "simulateTransaction", async (tx, options) => {
    const response = h.response();
    const returns = tx.message.compiledInstructions.filter(ix =>
      tx.message.staticAccountKeys[ix.programIdIndex].equals(h.dusk.program.programId)).map((ix) => {
      const decoded = h.dusk.program.coder.instruction.decode(Buffer.from(ix.data));
      assert.equal(decoded.name, "previewSwap");
      const mint = tx.message.staticAccountKeys[ix.accountKeyIndexes[2]];
      const fromBase = mint.equals(snapshot.account.baseSide.assetMint);
      const amount = BigInt(decoded.data.args.exactAssetIn.toString());
      sent.push({ fromBase, amount });
      return h.dusk.program.coder.types
        .encode("swapPreview", {
          ...previews[0],
          exactAssetIn: new BN(amount.toString()),
          amountOut: new BN(((amount * 997n) / 1000n).toString()),
          assetIn: fromBase ? { base: {} } : { quote: {} },
          assetOut: fromBase ? { quote: {} } : { base: {} },
          startPriceE18: new BN("1000000000000000000"),
        })
        .toString("base64");
    });
    assert.ok(returns.length <= 4);
    assert.equal(options.minContextSlot, slot);
    response.value.logs = returns.map((value) => prefix + value);
    response.value.returnData.data[0] = returns.at(-1);
    return response;
  });
  const quotes = await h.dusk.get.previewVirtualBookQuotes(snapshot);
  assert.equal(quotes.quotes.bids.length, 12);
  assert.equal(quotes.quotes.asks.length, 12);
  assert.equal(quotes.observedAt, snapshot.observedAt);
  assert.equal(quotes.firstQuoteSlot, slot);
  assert.equal(quotes.slot, slot);
  for (const direction of [true, false]) {
    const inputs = sent.filter((row) => row.fromBase === direction);
    assert.ok(inputs.every((row, i) => i === 0 || row.amount > inputs[i - 1].amount));
  }
  // A deeper book prices the curve's own levels at the depth asked for.
  const levels = projectDuskVirtualBookCurve(snapshot, 10, 24);
  sent.length = 0;
  const deep = await h.dusk.get.previewVirtualBookQuotes(snapshot, { levels: 24 });
  assert.equal(deep.quotes.bids.length, levels.bids.length);
  assert.equal(deep.quotes.asks.length, levels.asks.length);
  assert.ok(deep.quotes.bids.length > 12 || deep.quotes.asks.length > 12);
  assert.equal(sent.length, levels.bids.length + levels.asks.length);
  await assert.rejects(h.dusk.get.previewVirtualBookQuotes(snapshot, { levels: 51 }), /Invalid depth grouping/);
});
