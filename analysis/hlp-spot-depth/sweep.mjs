import { compare } from './model.mjs';

// Independent snapshots. Amounts use whole tokens. A budget is shared
// across fills inside a risk window via priorLoss, never replenished here.
const cases = [
  ...[1000, 3000, 10000, 30000, 100000, 300000].map(gross => ({ gross })),
  ...[0, 1, 5, 25, 50, 100].map(lossBps => ({ lossBps })),
  ...[0, 1, 150, 300, 600, 1500].map(hlpAge => ({ hlpAge })),
  ...[0, 150, 300, 600, 1500, 12000].map(ordinaryAge => ({
    ordinaryAdd: 10000000, gross: 300000, hlp: 0, feeBps: 0, ordinaryAge,
  })),
  { protocolBps: 1000, juniorBps: 2000 },
  { protocolBps: 4999 }, { feeBps: 0 }, { priorLoss: 500 },
  { hedgeDiscountBps: 10 }, { hedgeDiscountBps: 100 },
];
console.log('scenario,policy,trader_out,extra_out,post_spot,fee_used,principal_loss,loss_bps,depth_target_out,depth_target_spot,principal_needed_for_full_quote,trader_hedge_charge,external_quote_needed,within_fee_cap');
for (const params of cases) {
  const r = compare(params);
  const label = Object.entries(params).map(([k, v]) => k + '=' + v).join(' ');
  for (const policy of ['current', 'feesOnly', 'bounded', 'matchedFees', 'matchedBounded']) {
    const p = r[policy];
    const fullLoss = policy.startsWith('matched') ? Math.max(0, r.fullHedgeCost - r.available) : r.uncappedLoss;
    const values = [p.output, p.gain, p.price, p.feeUsed, p.loss, p.lossBps, r.targetOut, r.targetMark,
      fullLoss, p.traderCharge ?? 0, p.quoteNeeded ?? 0];
    console.log([label, policy, ...values.map(n => n.toFixed(8)), p.withinFeeCap ?? true].join(','));
  }
}
