// Deterministic TEST-DATA conversion. Original devnet captures stay untouched.
// The pinned predecessor is the final layout-13 revision. Fixtures are derived
// at the current market layout, the only one the program reads.
const {execFileSync} = require('node:child_process');
const {readFileSync,writeFileSync} = require('node:fs');
const {createHash} = require('node:crypto');
const {BorshAccountsCoder,BorshCoder,BN} = require('@coral-xyz/anchor');
const {PublicKey} = require('@solana/web3.js');
const predecessor='06094229d4a5a3858bf16bb4a2119157ca67b1cb';
const original=path=>execFileSync('git',['show',`${predecessor}:${path}`],{maxBuffer:16*1024*1024});
const oldIdl=JSON.parse(original('packages/dusk-sdk/src/idl_v2.json'));
const newIdl=JSON.parse(readFileSync('target/idl/dusk.json'));
const oldCoder=new BorshAccountsCoder(oldIdl),newCoder=new BorshAccountsCoder(newIdl);
const zeroKey=new PublicKey(new Uint8Array(32));
const constant=name=>Number(newIdl.constants.find(entry=>entry.name===name).value);
const layout=constant('MARKET_LAYOUT_VERSION');
const minimumAmountDecimals=constant('MIN_AMOUNT_DECIMALS');
const priceFactor=new BN(newIdl.constants.find(entry=>entry.name==='PRICE_SCALE').value).div(new BN(1_000_000_000));
// Internal quantities the captures stored at max(9, base, quote) decimals.
// The current layout stores them at max(MIN_AMOUNT_DECIMALS, base, quote).
// Raw atoms, shares, rates and per-share ratios keep their units.
const MARKET_AMOUNTS=[
  ['oracle','recognized_tail_liquidity'],
  ['amm','concentrated_curve_cache','tail_liquidity'],
  ['amm','concentrated_curve_cache','concentrated_liquidity'],
  ['amm','retention_required_nad'],['amm','retention_stop_nad'],['amm','retention_hard_cap_nad'],
  ['amm','deferred_controller_target','required_nad'],
  ['amm','deferred_controller_target','evaluated_base_reserve_nad'],
  ['amm','deferred_controller_target','evaluated_quote_reserve_nad'],
  ['amm','frozen_base_vault_base_offset_nad'],['amm','frozen_base_vault_quote_offset_nad'],
  ['amm','frozen_quote_vault_base_offset_nad'],['amm','frozen_quote_vault_quote_offset_nad'],
  ['base_hlp_vault','residual_exposure'],['quote_hlp_vault','residual_exposure'],
  ['base_hlp_vault','last_nav_nad'],['quote_hlp_vault','last_nav_nad'],
  ['risk','observed_curve_depth_nad'],['risk','curve_depth_ema_nad'],
];
const PREVIEW_AMOUNTS=[
  ['retention_required_nad'],['retention_stop_nad'],['retention_hard_cap_nad'],
  ['ordinary_base_reserve_nad'],['ordinary_quote_reserve_nad'],
];
// Prices the captures stored as whole-nad `*_nad` fields. The current
// layout stores them as u128 `*_e18` fields at PRICE_SCALE; each restates its
// captured value from the `_nad` field of the same name at that scale.
const MARKET_PRICES=[
  ['amm','center_price_e18'],['amm','price_ema_e18'],['amm','last_trade_price_e18'],
  ['amm','launch_reference_price_e18'],['amm','deferred_controller_target','center_price_e18'],
  ['last_marginal_observation_e18'],
  ['oracle','last_observation','price_e18'],['oracle','last_observation','confidence_e18'],
  ['risk','base_price_ema_e18'],['risk','quote_price_ema_e18'],
  ['risk','directional_base_price_ema_e18'],['risk','directional_quote_price_ema_e18'],
  ['risk','cached_spot_base_price_e18'],['risk','cached_spot_quote_price_e18'],
  ['base_hlp_vault','cached_settlement_price_e18'],['quote_hlp_vault','cached_settlement_price_e18'],
  // The curve's square-root coordinates move from sqrt(price) * 1e9 to
  // sqrt(price) * 1e18: the same factor, PRICE_SCALE / 1e9.
  ['amm','concentrated_curve_cache','core_lower_sqrt_price_e18'],
  ['amm','concentrated_curve_cache','core_upper_sqrt_price_e18'],
  ['amm','concentrated_curve_cache','outer_lower_sqrt_price_e18'],
  ['amm','concentrated_curve_cache','outer_upper_sqrt_price_e18'],
];
const PREVIEW_PRICES=[
  ['start_price_e18'],['trade_end_price_e18'],['reserve_end_price_e18'],['center_price_e18'],
  ['price_ema_e18'],['lower_range_price_e18'],['upper_range_price_e18'],['final_spot_price_e18'],
];
function amountFactor(market) {
  const decimals=Math.max(market.base_side.asset_decimals,market.quote_side.asset_decimals);
  return new BN(10).pow(new BN(Math.max(minimumAmountDecimals,decimals)-Math.max(9,decimals)));
}
function restate(value,paths,factor) {
  for(const path of paths) {
    const parent=path.slice(0,-1).reduce((object,key)=>object[key],value);
    parent[path.at(-1)]=parent[path.at(-1)].mul(factor);
  }
}
function carryPrices(value,old,paths) {
  for(const path of paths) {
    const parent=path.slice(0,-1).reduce((object,key)=>object[key],value);
    const captured=path.slice(0,-1).reduce((object,key)=>object[key],old)[path.at(-1).replace(/_e18$/,'_nad')];
    if(captured===undefined)throw new Error(`no captured price for ${path.join('.')}`);
    parent[path.at(-1)]=new BN(captured).mul(priceFactor);
  }
}
function adapt(value,type) {
  if (typeof type==='string') {
    if (value!==undefined) return value;
    if(type==='pubkey')return zeroKey;
    if(type==='bool')return false;
    if(type==='string')return '';
    if(type==='bytes')return Buffer.alloc(0);
    return /^(u64|u128|i64|i128)$/.test(type)?new BN(0):0;
  }
  if(type.array)return Array.from({length:type.array[1]},(_,i)=>adapt(value?.[i],type.array[0]));
  if(type.vec)return (value??[]).map(v=>adapt(v,type.vec));
  if(type.option)return value==null?null:adapt(value,type.option);
  const def=newIdl.types.find(t=>t.name===(type.defined.name??type.defined));
  if(def.type.kind==='enum')return value??{[def.type.variants[0].name]:{}};
  return Object.fromEntries(def.type.fields.map(field=>[field.name,adapt(value?.[field.name],field.type)]));
}
function encode(data) {
  const old=oldCoder.decode('Market',data);
  const market=adapt(old,{defined:{name:'Market'}});
  market.version=layout;
  market.config.irm.lower_utilization_bps=7_500;
  market.config.irm.upper_utilization_bps=old.config.irm.borrow_utilization_limit_bps;
  restate(market,MARKET_AMOUNTS,amountFactor(market));
  carryPrices(market,old,MARKET_PRICES);
  return encodeAccount('Market',market);
}
function encodeAccount(name,value) {
  const body=Buffer.alloc(32_768);
  const size=newCoder.accountLayouts.get(name).layout.encode(value,body);
  return Buffer.concat([newCoder.accountDiscriminator(name),body.subarray(0,size)]);
}
const oldAuthority=oldCoder.decode('FutarchyAuthority',original('programs/dusk/src/tests/fixtures/vob-authority-20260929.bin'));
const adaptedAuthority=adapt(oldAuthority,{defined:{name:'FutarchyAuthority'}});
// Outflow breaker fields: one listed guardian (the smoke suite's first
// guardian; unused slots are the default key) and a 10% daily cap share.
adaptedAuthority.guardians={keys:[new PublicKey('3YL87sTCrHMB6DYKorE9CCN4dL45kZPahoREcMLDY6QV'),...Array(4).fill(PublicKey.default)]};
adaptedAuthority.outflow_cap_bps=1_000;
const authority=encodeAccount('FutarchyAuthority',adaptedAuthority);
// The FutarchyAuthority layout last changed at Market layout 25 (guardian list
// and outflow cap share), so its derived fixture carries that name.
const authorityTarget='programs/dusk/src/tests/fixtures/vob-authority-layout25.bin';
writeFileSync(authorityTarget,authority);
process.stdout.write(`${authorityTarget} ${createHash('sha256').update(authority).digest('hex')}\n`);
for(const name of ['hlp-entry','vob-market','hlp-entry-funding']) {
  const target=`programs/dusk/src/tests/fixtures/${name}-layout${layout}.bin`;
  const data=encode(original(`programs/dusk/src/tests/fixtures/${name}-layout13.bin`));
  writeFileSync(target,data);
  process.stdout.write(`${target} ${createHash('sha256').update(data).digest('hex')}\n`);
}
const batch=JSON.parse(original('packages/dusk-sdk/scripts/fixtures/virtual-book-batch-layout13.json'));
const batchFactor=amountFactor(oldCoder.decode('Market',Buffer.from(batch.result.value.accounts[0].data[0],'base64')));
batch.result.value.accounts[0].data[0]=encode(Buffer.from(batch.result.value.accounts[0].data[0],'base64')).toString('base64');
batch.result.value.accounts[0].space=Buffer.from(batch.result.value.accounts[0].data[0],'base64').length;
const oldTypes=new BorshCoder(oldIdl).types,newTypes=new BorshCoder(newIdl).types;
function preview(data) {
  const captured=oldTypes.decode('SwapPreview',Buffer.from(data,'base64'));
  const decoded=adapt(captured,{defined:{name:'SwapPreview'}});
  restate(decoded,PREVIEW_AMOUNTS,batchFactor);
  carryPrices(decoded,captured,PREVIEW_PRICES);
  return newTypes.encode('SwapPreview',decoded).toString('base64');
}
const prefix=`Program return: ${batch.programId} `;
const nextProgram=newIdl.address;
batch.result.value.logs=batch.result.value.logs.map(line=>line.startsWith(prefix)?`Program return: ${nextProgram} `+preview(line.slice(prefix.length)):line.replaceAll(batch.programId,nextProgram));
batch.result.value.returnData.data[0]=preview(batch.result.value.returnData.data[0]);
for (const account of batch.result.value.accounts) {
  if (account.owner===batch.programId) account.owner=nextProgram;
}
const adaptedMarket=newCoder.decode('Market',Buffer.from(batch.result.value.accounts[0].data[0],'base64'));
const [marketAddress,marketBump]=PublicKey.findProgramAddressSync([Buffer.from('market_v2'),adaptedMarket.base_side.asset_mint.toBuffer(),
  adaptedMarket.quote_side.asset_mint.toBuffer(),Buffer.from(adaptedMarket.params_hash)],new PublicKey(nextProgram));
batch.market=marketAddress.toBase58();
// The stored bump belongs to the market's address under the current program.
if(adaptedMarket.bump!==marketBump){
  adaptedMarket.bump=marketBump;
  batch.result.value.accounts[0].data[0]=encodeAccount('Market',adaptedMarket).toString('base64');
}
batch.programId=nextProgram;
batch.result.value.returnData.programId=nextProgram;
batch.derivedFrom=`layout-13 regression fixture at ${predecessor}`;
batch.schemaAdaptation=`Layout ${layout}: independent unconfigured continuous fee-auction curves, independent utilization and risk-coverage target bands, and amounts counted in at least ${minimumAmountDecimals} decimals. The two persistent hLP funding pricing offsets start at zero, and the accrued-interest ledger starts empty, so the first accrual recognizes the captured outstanding interest and credits it to the holders of record. Forfeited hLP principal units, forfeited srLP units, the junior over-burn carry, the hLP public-interest carries, the hLP write-off recovery exemptions and terminal-settled flags, the operator manager-nonce counter and the one-way admission depth start at zero. Existing financial state is preserved: the former utilization admission threshold becomes the utilization rate upper target, every stored curve, depth, retention, NAV and hLP offset quantity is restated at the twelve-decimal minimum, and every captured whole-nad price is restated as a u128 at PRICE_SCALE.`;
const batchTarget=`packages/dusk-sdk/scripts/fixtures/virtual-book-batch-layout${layout}.json`;
writeFileSync(batchTarget,JSON.stringify(batch,null,2)+'\n');
process.stdout.write(`${batchTarget}\n`);
