// Independent bank-side reconciliation of direct liquidity instructions.
// Read account bytes on both sides of the transaction, outside the program.
const { BorshEventCoder, BorshInstructionCoder } = require("@coral-xyz/anchor");
const { unpackAccount, unpackMint, getTransferFeeAmount } = require("@solana/spl-token");
const idl = require("../target/idl/dusk.json");
const events = new BorshEventCoder(idl);
const decoder = new BorshInstructionCoder(idl);
const routes = {add_liquidity:"LiquidityAdded", remove_liquidity:"LiquidityRemoved",
  deposit_single_sided:"HlpOpened", withdraw_single_sided:"HlpClosed"};
const tag = Buffer.alloc(8);
tag.writeBigUInt64LE(0x1d9acb512ea545e4n);
const number = v => BigInt(v.toString());

function capture(bank, ix, op, keys, coder) {
  if (!Object.hasOwn(routes, op)) return;
  const instruction = idl.instructions.find(i => i.name === op);
  const pk = Object.fromEntries(instruction.accounts.map(({name}, i) => [name, ix.keys[i].pubkey]));
  const args = decoder.decode(Buffer.from(ix.data)).data.args;
  const hedged = op.endsWith("_single_sided");
  const deposit = op === "add_liquidity" || op === "deposit_single_sided";
  const lp = hedged ? "owner_hlp_account" : "owner_srlp_account";
  const receiptMint = hedged ? "target_hlp_mint" : "srlp_mint";
  const snapshot = () => {
    const balances = {};
    for (const name of [lp, "base_reserve_vault", "quote_reserve_vault",
        ...(hedged ? ["owner_target_account"] : ["owner_base_account", "owner_quote_account"])]) {
      const acc = bank.getAccount(pk[name]);
      if (!acc) continue;
      const token = unpackAccount(pk[name], {...acc, data: Buffer.from(acc.data)}, acc.owner);
      balances[name] = {value: token.amount, held: getTransferFeeAmount(token)?.withheldAmount ?? 0n};
    }
    const mint = bank.getAccount(pk[receiptMint]);
    const supply = mint && unpackMint(pk[receiptMint], {...mint, data: Buffer.from(mint.data)}, mint.owner).supply;
    return {balances, supply};
  };
  const before = snapshot();
  const prior = bank.getAccount(pk.market);
  const rawMarket = prior && Buffer.from(prior.data);
  return result => {
    const found = [];
    for (const group of result.innerInstructions()) for (const inner of group) {
      const cmd = inner.instruction(), data = Buffer.from(cmd.data());
      if (!keys.get(cmd.programIdIndex())?.equals(ix.programId) || !data.subarray(0,8).equals(tag)) continue;
      const ev = events.decode(data.subarray(8).toString("base64"));
      if (ev?.name === routes[op] || (op === "withdraw_single_sided" && ev?.name === "OrphanedHlpClosed"))
        found.push(ev);
    }
    if (found.length !== 1) throw Error("expected a single liquidity receipt for " + op);
    const {name, data: e} = found[0];
    const state = coder.decode("Market", Buffer.from(bank.getAccount(pk.market).data));
    const after = snapshot();
    const problems = [];
    const eq = (label, a, b) => {
      if (number(a) !== number(b)) problems.push([label, String(a), String(b)]);
    };
    const delta = (name, field="value") => {
      if (!after.balances[name] || (!before.balances[name] && name.includes("reserve")))
        throw Error("missing balance for " + name);
      return after.balances[name][field] - (before.balances[name]?.[field] ?? 0n);
    };
    const orphan = name === "OrphanedHlpClosed";
    const side = hedged && number(e.asset_side) === 1n ? "quote" : "base";
    const units = number(hedged ? e.hlp_amount : e.srlp_amount);
    if (!e.market.equals(pk.market) || !(orphan ? e.caller : e.owner).equals(pk.owner))
      problems.push(["receipt identity"]);
    if (orphan) {
      eq("no live receipts before", before.supply, 0n);
      eq("no live receipts after", after.supply, 0n);
      eq("no orphan payment", delta("owner_target_account"), 0n);
      for (const asset of ["base", "quote"]) eq("no orphan cash out", delta(asset+"_reserve_vault"), 0n);
      return {name, problems, orphan:true};
    }
    eq("receipt tokens", delta(lp), deposit ? units : -units);
    if (hedged) {
      eq("receipt supply change", after.supply - before.supply, delta(lp));
      eq("minted supply", after.supply, e.hlp_supply);
      eq("vault receipts", state[side+"_hlp_vault"].hlp_supply, e.hlp_supply);
    } else {
      // The mint excludes the permanent seed, junior reserve and forfeits.
      const shares = state.base_side.shares;
      eq("forfeits", shares.forfeited_srlp_supply, state.quote_side.shares.forfeited_srlp_supply);
      const internal = 1000n + number(state.tranches.junior_reserve_shares) + number(shares.forfeited_srlp_supply);
      eq("senior supply", after.supply + internal, e.srlp_supply);
    }
    if (!deposit) eq("burn request", units, hedged ? args.hlp_amount : args.srlp_amount);
    if (deposit && units < number(hedged ? args.min_hlp_amount : args.min_srlp_amount))
      problems.push(["receipt minimum"]);
    let withheld = 0n;
    for (const asset of ["base","quote"]) {
      eq(asset+" supply", state[asset+"_side"].shares.srlp_supply, e.srlp_supply);
      eq(asset+" live", state[asset+"_side"].reserves.live_reserve, e[asset+"_live_reserve"]);
      const reserve = asset+"_reserve_vault";
      if (hedged && asset !== side) {
        eq(asset+" unchanged cash", delta(reserve), 0n);
        continue;
      }
      const wallet = hedged ? "owner_target_account" : "owner_"+asset+"_account";
      const fee = delta(deposit ? reserve : wallet, "held");
      withheld += fee;
      eq(asset+" conservation", delta(wallet)+delta(reserve)+fee, 0n);
      if (deposit) {
        eq(asset+" reserve credit", delta(reserve), hedged ? e.deposit_amount : e[asset+"_reserve_credit"]);
        const ceiling = number(hedged ? args.deposit_amount : args[asset+"_deposit_amount"]);
        if (-delta(wallet) > ceiling) problems.push([asset+" input cap"]);
      } else {
        if (!hedged) eq(asset+" gross debit", -delta(reserve), e[asset+"_reserve_debit"]);
        eq(asset+" net output", delta(wallet), hedged ? e.amount_out : e[asset+"_owner_credit"]);
        const minimum = number(hedged ? args.min_target_amount_out : args["min_"+asset+"_amount_out"]);
        if (delta(wallet) < minimum) problems.push([asset+" minimum"]);
      }
    }
    let funding;
    if (hedged) {
      const old = coder.decode("Market", rawMarket);
      const other = side === "base" ? "quote" : "base";
      const bucket = m => m.hlp_funding_limit[other];
      const initial = number(bucket(old).borrowed_bucket);
      const final = number(bucket(state).borrowed_bucket);
      eq("other funding bucket", old.hlp_funding_limit[side].borrowed_bucket,
         state.hlp_funding_limit[side].borrowed_bucket);
      funding = "native";
      if (number(state.oracle.policy.lambda_bps) > 0n) {
        const scale = a => 10n ** number(state[a+"_side"].asset_decimals);
        const value = delta(side+"_reserve_vault");
        const ema = number(state.risk[side+"_price_ema_e18"]);
        const amount = (deposit ? value : -value) * scale(other) * ema / (scale(side) * 10n**18n);
        if (!deposit) {
          eq("guided funding release", final, initial > amount ? initial - amount : 0n);
          funding = "guidedRelease";
        } else if (initial === 0n || number(bucket(old).last_decay_slot) === number(bucket(state).last_decay_slot)) {
          eq("guided funding deposit", final, initial + amount);
          funding = "guidedDeposit";
        } else {
          // The earlier bucket partially decays before the deposit. Its
          // limit depends on the earlier borrow depth, outside this check.
          if (final < amount || final > initial+amount) problems.push(["guided funding decay"]);
          funding = "guidedDecay";
        }
      }
    }
    return {name, problems, fee: withheld > 0n, side: hedged ? side : "both", funding};
  };
}
module.exports = {capture};
