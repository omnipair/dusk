import test from 'node:test';
import assert from 'node:assert/strict';
import { compare } from './model.mjs';

const close = (a, b) => assert.ok(Math.abs(a - b) <= 1e-9 * Math.max(1, Math.abs(b)), a + ' vs ' + b);

test('one-minute age weighting and 11M live reserve example', () => {
  const params = { hlp: 0, ordinaryAdd: 10_000_000, gross: 300_000, feeBps: 0 };
  for (const ordinaryAge of [0, 1, 150, 300, 1500, 12_000]) {
    const r = compare({ ...params, ordinaryAge });
    const old = r.R - r.pending;
    close(r.current.output, old * r.gross / (old + r.gross));
    close(r.bounded.output, r.current.output);
  }
  close(compare(params).surcharge, 300_000 * 3 / 14);
  close(compare({ ...params, ordinaryAge: 300 }).pending, 5_000_000);
});

test('exact inverse recovers the fill but cannot reproduce the deeper mark', () => {
  const r = compare({ lossBps: 100 });
  close(r.current.output, 90661.08938801491);
  close(r.feesOnly.output, 90743.77159483543);
  close(r.bounded.output, 93486.27867725199);
  close(r.bounded.output, r.targetOut);
  close(r.bounded.loss, 3327.26269696238);
  assert.ok(r.bounded.price < r.current.price && r.current.price < r.targetMark);
});

test('limits apply to the remaining budget and protect prior revenue', () => {
  const r = compare({ priorLoss: 400 });
  close(r.bounded.loss, 100);
  close(compare({ priorLoss: 500 }).bounded.loss, 0);
  close(compare({ hlpAge: 0 }).bounded.gain, 0);
  close(compare({ feeBps: 0 }).feesOnly.gain, 0);
  close(compare({ roundingReserve: 200 }).feesOnly.gain, 0);
  close(compare({ protocolBps: 1000, juniorBps: 2000 }).available, 72);
  close(compare({ protocolBps: 4999 }).available, 0.06);
  close(compare({ gross: 1000 }).bounded.loss, 0);
});

test('cash, fees, vault equity and hedge reconcile over a size and age grid', () => {
  for (const gross of [1, 1000, 100000, 300000, 4000000]) {
    for (const hlpAge of [0, 1, 300, 12000]) {
      for (const ordinaryAdd of [0, 10000000]) {
        for (const protocolBps of [0, 1000, 4999]) {
          const r = compare({ gross, hlpAge, ordinaryAdd, protocolBps, juniorBps: 1000 });
          assert.ok(r.current.net >= gross / 2);
          assert.ok(r.current.output <= r.feesOnly.output && r.feesOnly.output <= r.bounded.output);
          assert.ok(r.bounded.output <= r.targetOut + 1e-7);
          assert.ok(r.bounded.loss <= r.remaining && r.feesOnly.loss === 0);
          for (const p of [r.current, r.feesOnly, r.bounded]) {
            close(p.invariant, r.R * r.R);
            close(p.equity + p.loss, 500000);
            close(p.oppositeClaim, p.indexedDebtAfterRebuild);
            close(gross + p.loss, p.net + r.surcharge + r.protocol + r.junior + r.ordinaryFees + p.feeLeft);
            assert.ok(p.feeLeft >= -1e-9);
          }
        }
      }
    }
  }
});

test('unreachable output stays capped and invalid scenarios are refused', () => {
  const r = compare({ gross: 4000000 });
  assert.equal(r.required, Infinity);
  assert.ok(r.bounded.output < r.R);
  for (const args of [{ gross: 0 }, { hlp: -1 }, { halfLife: 0 }, { protocolBps: 5000 }]) {
    assert.throws(() => compare(args), RangeError);
  }
});

test('matched hedge reconciles input, output, debt and the remaining ordinary depth', () => {
  for (const hedgeDiscountBps of [0, 10, 100, 500]) {
    for (const hlpAge of [0, 300, 12000]) {
      for (const gross of [1000, 10000, 100000, 300000, 4000000]) {
        const r = compare({ gross, hedgeDiscountBps, hlpAge });
        for (const p of [r.matchedFees, r.matchedBounded]) {
          close(p.net + p.traderCharge + r.fee + r.surcharge, gross);
          close(p.soldToHedge, p.removedBase + p.traderCharge + p.feeUsed);
          close(p.soldToHedge * p.price * (1 - hedgeDiscountBps / 10000), p.quoteNeeded);
          close(p.feeUsed + p.traderCharge + p.loss, p.cost);
          close(p.debt, p.oppositeClaim);
          close(p.invariant, r.R * r.R);
          close((r.R + r.H - p.output - p.releasedQuote) / (r.R + r.H + p.net - p.removedBase), p.price);
          assert.ok(p.loss <= r.remaining && p.feeUsed <= r.available);
        }
        assert.equal(r.matchedFees.loss, 0);
        assert.ok(r.matchedBounded.output >= r.matchedFees.output);
      }
    }
  }
  const r = compare({ lossBps: 100 });
  close(r.matchedBounded.output, r.targetOut);
  close(r.matchedBounded.price, r.targetMark);
  close(r.matchedBounded.loss, 500000 * (99700 / 1500000) ** 2 - 100);
  assert.equal(compare({ gross: 10000000 }).matchedBounded.withinFeeCap, false);
  assert.ok(compare({ gross: 1000, hedgeDiscountBps: 100 }).matchedFees.gain < 0);
});
