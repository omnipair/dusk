// Opt-in local Mocha preload. Observe complete transactions at the LiteSVM
// boundary, including calls which bypass LiteSVMConnection. Never send RPCs.
const { AddressLookupTableAccount, TransactionMessage } = require("@solana/web3.js");
const { LiteSVM } = require("../tests/utils/litesvm/index.js");
const { BorshAccountsCoder } = require("@coral-xyz/anchor");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const liquidity = require("./liquidity_frames.cjs");
const path = require("node:path");
const idl = require("../target/idl/dusk.json");
const coder = new BorshAccountsCoder(idl);
const market = Buffer.from(idl.accounts.find(a => a.name === "Market").discriminator);
const hex = bytes => Buffer.from(bytes).subarray(0,8).toString("hex");
const names = new Map(idl.instructions.map(i => [hex(i.discriminator), i.name]));
const fingerprint = x => createHash("sha256").update(JSON.stringify(x)).digest("hex");
const report = {binary: createHash("sha256").update(fs.readFileSync(process.env.DUSK_TEST_BINARY ?? path.join(__dirname,
  "../target/deploy/dusk.so"))).digest("hex"), transactions: 0, versioned: 0,
  bundled: 0, rollback: 0, neutral: 0, records: [], violations: []};
const frame = account => {
  if (!account || !Buffer.from(account.data).subarray(0,8).equals(market)) return null;
  const state = coder.decode("Market", Buffer.from(account.data));
  const side = s => [s.reserves, s.shares.srlp_supply, s.asset_decimals];
  const vault = v => [v.srlp_shares, v.debt_shares, v.debt_principal];
  return fingerprint([state.amm, state.oracle, side(state.base_side), side(state.quote_side),
    vault(state.base_hlp_vault), vault(state.quote_hlp_vault), state.config]);
};
const stable = new Set(["update_lp_metadata","burn_retired_junior","announce_operator_change",
  "resolve_operator_change","remove_market_manager","initialize_operator_revenue",
  "set_yield_recipient","set_harvest_authority","initialize_lp_transfer_hook",
  "withdraw_repaid_leverage","create_leverage_delegation","update_leverage_delegation",
  "close_leverage_delegation","rotate_hlp_cohort","burn_retired_hlp_receipt"]);
// Reconstruct v0 instructions with the bank's actual address tables. Keep
// simulations separate: they can cover a preview but never prove a commit.
function wrap(method) {
 const original = LiteSVM.prototype[method];
 const simulated = method === "simulateTransaction";
 LiteSVM.prototype[method] = function(tx) {
  let instructions = tx.instructions, keys;
  if (!instructions) {
    report.versioned++;
    const addressLookupTableAccounts = tx.message.addressTableLookups.map(({accountKey}) =>
      new AddressLookupTableAccount({key: accountKey,
        state: AddressLookupTableAccount.deserialize(this.getAccount(accountKey).data)}));
    keys = tx.message.getAccountKeys({addressLookupTableAccounts});
    instructions = TransactionMessage.decompile(tx.message, {addressLookupTableAccounts}).instructions;
  }
  const calls = instructions.filter(ix => ix.programId.toString() === idl.address);
  if (!calls.length) return original.call(this, tx);
  const ops = calls.map(ix => names.get(hex(ix.data)) || "fallback");
  const snapshots = new Map();
  for (const ix of calls) for (const {pubkey} of ix.keys) {
    const a = this.getAccount(pubkey);
    if (a && a.owner.toString() === idl.address && Buffer.from(a.data).subarray(0,8).equals(market))
      snapshots.set(pubkey.toString(), {pubkey, data: Buffer.from(a.data), funds: String(a.lamports)});
  }
  const inspect = !simulated && ops.length === 1 && liquidity.capture(this, calls[0], ops[0],
    keys ?? {get: i => tx.compileMessage().accountKeys[i]}, coder);
  const result = original.call(this, tx);
  const failed = Boolean(typeof result?.err === "function" ? result.err() : result?.err);
  if (!simulated) report.transactions++;
  if (!simulated && ops.length > 1) report.bundled++;
  const row = {ops, failed, simulated, versioned: !tx.instructions, markets: []};
  report.records.push(row);
  if (inspect && !failed) {
    row.liquidity = inspect(result);
    if (row.liquidity.problems.length) report.violations.push({ops, ...row.liquidity});
  }
  for (const {pubkey,data,funds} of snapshots.values()) {
    const after = this.getAccount(pubkey);
    // Rollback applies to the whole existing market account, including lamports.
    if (failed || simulated) {
      if (!simulated) report.rollback++;
      if (!after || !data.equals(Buffer.from(after.data)) || String(after.lamports) !== funds)
        report.violations.push({ops, reason:"failed or simulated transaction changed a market"});
      row.markets.push({rollback: true});
      continue;
    }
    // A migration may have a shorter pre-state, so its legacy layout is not decoded.
    if (ops.includes("extend_market")) { row.markets.push({migration:true}); continue; }
    const prior = frame({data}), next = frame(after);
    row.markets.push({prior, next});
    if (ops.every(op => stable.has(op) || op.startsWith("preview_"))) {
      report.neutral++;
      if (prior !== next) report.violations.push({ops,reason:"neutral price state changed"});
    }
  }
  return result;
 };
}
wrap("sendTransaction");
wrap("simulateTransaction");
process.on("exit", () => {
  const output = process.env.DUSK_FRAME_REPORT || "target/fv/frames.json";
  fs.mkdirSync(path.dirname(output), {recursive:true});
  fs.writeFileSync(output, JSON.stringify(report,null,2));
  if (!report.rollback || !report.neutral || report.violations.length) {
    console.error("Missing or violated market frame", report.rollback, report.neutral, report.violations);
    process.exitCode = 1;
  }
});
