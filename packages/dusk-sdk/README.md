# @omnipair/dusk-sdk

Current loss and fee specification: [junior-first credit loss waterfall](../../docs/CREDIT_LOSS_WATERFALL.md).

For volume, fee, and borrower-interest consumers, see the
[accounting event contract](../../programs/dusk/ACCOUNTING_EVENTS.md).
`SwapExecuted` covers spot and leverage AMM executions and the market state they
leave behind. `BorrowInterestAccrued`
separates credit, margin, and hLP accrual; `BorrowInterestPaid` reports actual
collections with the same source attribution. Typed events and their
`SwapOrigin`/`DebtSource` discriminants are exported from this package.

TypeScript SDK for Dusk, the Omnipair V2 protocol architecture. This package
targets Dusk market layout 24. Decode market accounts with the packaged IDL and check their version against the exported `MARKET_LAYOUT_VERSION`.

**4.0.0 changes the price scale (breaking).** Every Dusk price (the `*E18`
account, event, preview and argument fields, delegate order triggers and
limits included) is a u128 with eighteen decimals: `PRICE_SCALE` is 1e18 and
`PRICE_DECIMALS` 18, read from the IDL. A price of 1.0 quote per base was
`1_000_000_000` in 3.x and is `1_000_000_000_000_000_000` now. Prices below
1e-9 are no longer floored to whole nad. Each price EMA is the nearest
whole unit with a signed remainder in billionths of a unit beside it
(`*PriceEmaRemainderNad`). The concentrated curve cache's band bounds are
`*SqrtPriceE18`, `sqrt(price) * 1e18` (they were `*SqrtPriceNad` at 1e9).
Rates, ratios and `*Nad` quantities keep their scales.

## Market checks and instruction accounts

For Pyth markets, pass a trusted `pythCatalog` to
`write.initializeMarketInstruction` to require an ordered mint and feed match.
Before marking an existing Pyth market as verified, call
`assertPythMarketBinding(state.oracle.policy, state.baseSide.assetMint, state.quoteSide.assetMint, catalog)`.
Each entry has `baseMint`, `quoteMint` and a 32-byte `baseFeedId`. Ratio entries
also need a 32-byte `quoteFeedId`. Source the catalog independently. A valid
Pyth signature alone cannot establish which SPL mints a feed represents.
Omitting the catalog leaves the choice with the market creator.

`fetchTransferFeeNotices(connection, [baseMint, quoteMint])` returns
`mints[i].issuer` alongside each fee notice. Review mint, freeze, pause,
permanent delegate, default account state and transfer-hook settings before accepting an asset.
Those controls can change after launch.

The deposit and hLP capacity preview builders now resolve the other vault's
mint. Raw clients must supply read-only `oppositeHlpMint` after `targetHlpMint`
on both instructions. Raw `initializeJunior`, `fundJuniorSeed` and
`claimOperatorRevenue` calls need the canonical read-only `futarchyAuthority`
after `market`. Use the SDK and program from the same revision.

## Bounded oracle markets

Market creation selects native or oracle-guided pricing in the same
`initializeMarket` instruction. In the SDK, omit `oracle` (or pass `null`) for
native pricing at λ = 0; pass an `OraclePolicyInput` to launch with that policy:

```typescript
const instruction = await dusk.write.initializeMarketInstruction({
  ...creationParams,
  oracle: policy, // omit or use null for native pricing
});
```

The creator does not send a separate oracle-configuration instruction. Creation
validates and stores the policy atomically with the market and its LP metadata;
`MarketCreated.oracle` reports the selected policy. Creation needs no live feed
account. First liquidity and subsequent price-sensitive operations authenticate
a current report when λ is positive. An invalid initial policy rolls back market
creation and the treasury creation charge.

Guided creation has no independent opening price: omit `bootstrapPriceE18` or
pass zero. The SDK and program reject a nonzero value when λ is positive.

A market launches at a price from 1e-12 to 1e12 quote per whole base token
(`MIN_LAUNCH_PRICE_E18` to `MAX_LAUNCH_PRICE_E18`). Creation rejects a
nonzero `bootstrapPriceE18` outside that range, and the first deposit rejects
the price it would seed (the oracle price on a guided market) with
`LaunchPriceOutOfRange`. Later trades may move the price anywhere. With a
bootstrap price, the first deposit's quote reserve credit must be
`firstDepositQuoteCredit(market, baseAmount)`, the cost of the base at that
price rounded up to a whole atom, or one atom less; `previewAddLiquidity`
returns that credit when the quote cap allows it. The credit is what the
reserve receives after any Token-2022 transfer fee: send
`firstDepositQuoteDeposit(market, baseAmount, quoteTransferFee)` as the
`quoteDepositAmount`, the credit grossed up by the quote mint's fee as the
program grosses it up. A larger amount is clamped to the same transfer, so
pass more if a scheduled fee change may land first. The price the deposit
seeds must also lie within 10 bps of the bootstrap price, so a deposit whose
cost is only a few quote atoms is refused with `InvalidSettlementPrice`.
Add and remove liquidity first apply a due, funded recenter on concentrated
markets, which costs about as much as a recentering swap (see "Compute
budgets"). New shares are priced
including any retained recenter surcharge the controller could not yet deploy,
and `previewAddLiquidity` returns the same amount.

`addLiquidityInstruction` takes two maximum gross spends. On the first guided
deposit the validated execution-time report sets their usable ratio; base is
rounded down and quote up to token atoms, and unused tokens stay in the owner's
wallet. The existing `minSrlpAmount` floor still applies. Native first deposits
keep their caller-selected ratio, and subsequent deposits remain proportional
to existing reserves. The first-deposit change preserves all wire layouts.

Every market can later activate an oracle, change its source/weight/cap, or return
to native pricing through the existing parameter-proposal lifecycle.
`parameterUpdate.oracle(policy)` creates the proposal update. Subsequent changes
are creation-only, including before first liquidity; no post-creation setter
remains. `oraclePolicy()` validates the wire format. Positive weights are
1–9,999 bps and a nonempty policy's adjustment multiplier must exceed one;
there are no creation-time oracle ceilings or automatic outage-driven changes.
See [the implementation contract](../../docs/OP_GAMM_IMPLEMENTATION_STATUS.md)
for the coupled swap, lending and hLP behavior.

Use `marketCreationLookupTablePlan` and `marketCreationV0Transaction` for the
creation transaction. The latter rejects a packet larger than 1,232 bytes;
metadata and optional setup instructions must fit alongside the selected policy.
An address lookup table compresses account addresses, not metadata or policy
bytes. The launch scripts accept optional `DUSK_ORACLE_POLICY_JSON` using
`OraclePolicyInput` field names (base58 addresses, 32-byte feed-ID arrays and
string values for large integers); omission selects native pricing. They resolve
the stored policy's feeds and compute budget when seeding liquidity.

The market address seed `paramsHash` is bound to the creator (the payer) and
the economic creation arguments: `initialize_market` rejects any value other
than SHA-256 over `dusk:market-params:v1`, the payer, and the Borsh-encoded
config, operator interest share, oracle policy, bootstrap price and launch fee
offset. `initializeMarketInstruction` derives it, and a supplied `paramsHash`
must match. To create LP mints for the market address first, call
`dusk.write.marketParamsHashFor({ payer, config, oracle, ... })`, or
`marketParamsHash(program.coder, ...)` with Anchor-shaped arguments.
`deriveMarketParamsHash` (the label hash) only finds markets created before
this binding.

Raw Anchor callers must include `oracle: null` or a serialized policy. The
`initializeMarket` argument layout now starts with `paramsHash`, followed by
`config` and `oracle`; rebuild instruction encoders and event decoders using the
vendored IDL. The removed `configureInitialOracle` instruction and
`InitialOracleConfigured` event are replaced by creation parameters and
`MarketCreated.oracle`.

Provider and feed layout are independent: normalized direct pair
(`NORMALIZED_ORACLE_V1`, format 1), fully verified Pyth ratio (`PYTH_RATIO_V2`, 2),
fully verified Pyth direct pair (`PYTH_DIRECT_V3`, 3), or normalized ratio
(`NORMALIZED_RATIO_V4`, 4). One feed must actually quote the ordered market pair;
META/USD alone is not META/USDC. Two feeds must share a denomination and include
an observed quote-asset price. Ratio uncertainty is rounded outward and each leg
is authenticated and checked for age and publication skew. Layout 8 stores
per-leg counters/content hashes so independent updates cannot hide normalized
report equivocation or rollback. Do not decode layout-7 accounts with this SDK.
A market selects the provider, feed identities, age and confidence policy. The normalized provider
must serialize the exact Borsh `NormalizedOracleV1` envelope defined in
[oracle.rs](../../programs/dusk/src/oracle.rs), including the underlying source
observation time, both mints and a monotonically increasing nonzero sequence.
Dusk does not fetch an off-chain report or give Horus special authority.

High-level builders fetch the policy and append feed accounts after the existing
hLP/hook prefix. Positive-weight transaction builders add the compute and heap
budgets. When composing **raw instructions**, add
`oracleComputeBudgetInstructions(policy)` once before constructing any
index-bound flash plan; do not prepend instructions after binding its indices.
Resolve `oracleReadAccounts(policy)` for direct Anchor calls. Zero weight needs
neither feed accounts nor OP budgets, only the ordinary limit in "Compute
budgets". Simulate the whole transaction, including
any provider update and callback: a passing isolated price calculation does not
establish route feasibility.

A stale or invalid source rejects price-sensitive operations. Direct repayment
in the debt token and adding collateral remain possible without a valid price;
this does not permit a collateral sale or removal. Oracle updates change the
market reference but do not execute an hLP hedge by themselves.

## Compute budgets

A transaction without a compute limit gets 200,000 units for each of its
instructions, less than many Dusk trades use. Every builder of a swap, liquidity, lending or leverage transaction
(`swapTransaction`, `buildOpenLeverageTransaction`, `referredBorrow` and so on)
therefore leads with a limit sized to the market. Leverage trades also request
a 256 KiB heap, since an opening across a curve-ramp step comes close to the
default 32 KiB. A bare instruction cannot carry a budget: when you compose
`swapInstruction` and the like yourself, add
`computeBudgetInstructions(action, market)` once, before binding any
instruction index.

The most one instruction used on the finished binary, over 1,400 random
markets with up to 24 trades each: from a small pool to a trillion tokens a side,
every dynamic fee on, up to nine days between trades, dust and large sizes, and a
curve-ramp step due:

| Action | CPMM | CPMM + hLP | Concentrated | Concentrated + hLP |
| --- | --- | --- | --- | --- |
| `swap` | 214k | 381k | 432k | 661k |
| `liquidity` (add, remove) | 229k | 283k | 447k | 527k |
| `lending` (collateral, borrow, repay) | 245k | 287k | 313k | 365k |
| `leverage` (open, increase, decrease, close) | 352k | 565k | 585k | 855k |

`COMPUTE_UNIT_LIMITS` adds at least 10% to these. Leverage takes the
1,400,000 maximum, since apps often add orders to the same transaction. An
ordinary swap costs far less than the maximum: about 96k on a CPMM and 114k on
a concentrated curve without hLP. Oracle-guided markets take
the oracle budget (1,400,000 units and a 256 KiB heap) for every action. A
token's transfer hook adds its own cost.

The runtime rejects a transaction with two compute limits or two heap requests,
and a priority fee is charged on the limit, not on what is used. To pay less,
simulate, then replace the limit in place with the simulated use plus a margin.

## Protocol revenue defaults

`DEFAULT_PROTOCOL_REVENUE_SHARE_BPS` is exported from the generated program IDL.
Its initial value is 2,000 bps (20%). It initializes the protocol share of base
swap fees and the separate additive borrower interest markup. Dynamic swap
surcharges remain excluded. Liquidation's charge is fixed at 3% of net debt
repaid, subject to available surplus, and all of it is protocol revenue
(`liquidationFee`); none of it goes to junior.

`initFutarchyAuthority` now accepts nullable `swapBps` and `interestBps`. Pass
`null` for the program default, or a number for an explicit override, including
zero. The FutarchyAuthority signer can subsequently change swap share or interest markup and the auction split.
The swap share stays below half: at most 4,999 bps (`MAX_PROTOCOL_SWAP_SHARE_BPS`
in the program). Initialization and `updateProtocolRevenue` refuse 5,000 or more
with `InvalidSwapFeeBps`. The depth refill needs it: a swap's step gives away at
most half its base fee and never more than the LPs' share, so with the protocol
under half the LPs keep more of every fee than its step can cost them. The
interest markup has no such cap. Before upgrading a deployment whose authority
holds 5,000 bps or more, lower it with `updateProtocolRevenue`: the program now
checks the stored share, and the protocol auctions refuse until it is lowered.
The bootstrap script uses the program defaults when `DUSK_PROTOCOL_SWAP_BPS` and
`DUSK_PROTOCOL_INTEREST_BPS` are unset. Regenerate clients for this instruction change.
Changing the Rust default affects new authorities and liquidation allocations;
existing authorities retain their configured swap share and interest markup.

The initial auction split remains 100% fee auctions / 0% buybacks. Referral
commissions come out of the protocol interest share before the auction split.
The separate voluntary-order service charge and flat market-creation charge
are not revenue-share percentages and are outside this default.

## Stored leverage margins

```typescript
import { getStoredLeverageMargins } from "@omnipair/dusk-sdk";

const position = await dusk.get.leveragePosition(positionAddress);
const { initialMarginBps, maintenanceMarginBps } = getStoredLeverageMargins(position);
// Or fetch and decode in one call:
const margins = await dusk.get.leverageMargins(positionAddress);
```

The helper reads the saved terms and applies the same conservative rate rounding
as Rust. It does not recalculate an existing position from live market crowding.
`admissionEquityCollateralNad` is collateral atoms times 1e9, not dollars or
debt-token atoms. These are required margin rates, not actual equity or an
executable leverage quote. Price and interest still change health. Simulate the
complete proposed transaction for openings, increases and withdrawals; executable
equity, cash and Token-2022 fees can impose tighter constraints.

`LeveragePositionOpened` and `LeveragePositionUpdated` include `marginTerms`.
Indexers should retain those fields per position and replace them on subsequent
position updates, rather than deriving old-position terms from current liquidity.

A `Dusk` instance is an enriched Anchor program facade. It exposes the raw
Anchor program through `dusk.program`, alongside typed on-chain reads and
previews through `dusk.get`, transaction builders through `dusk.write`, and
indexed historical data through `dusk.fetch`.

The package exports the generated Anchor IDL/types, PDA helpers, typed preview
decoders, a small write/read facade over the Dusk program, and an indexer client
for historical API data.

## Flash and emergency liquidations

`get.simulateWithContext(plan.instructions, { requireReturnData: false, lookupTables })`
preserves the absolute begin/settle indices in a built flash plan. Existing
compute budgets are retained (or explicitly overridden in place). A flash plan
missing either budget is rejected rather than silently shifted. Ordinary
previews receive a budget prefix. Set `preserveInstructionIndices: true` for
other programs with index-bound plans. Do not prepend instructions after `buildFlash`; pass
setup instructions through its `prefixInstructions` argument instead.

The auction start/fill/backstop and old full leverage-liquidation instructions
have been replaced. Use `dusk.liquidations` for either borrowing or leverage:

```typescript
const position = { market, position: positionAddress, kind: "leverage" as const,
  debtAsset: "quote" as const };
// Read-only simulation; no registration transaction is required.
const health = await dusk.liquidations.previewHealth(position);
const quote = await dusk.liquidations.preview({ ...position, maxRepayment: 1_000_000n });
const plan = await dusk.liquidations.buildFlash({
  ...position, buyer, maxRepayment: 1_000_000n,
  route: async (ctx) => {
    // Return instructions that sell collateral or pay from buyer inventory.
    // Settlement needs ctx.requiredPaymentCredit NET in ctx.repaymentVault;
    // transferring ctx.requiredPaymentGross credits that much after the debt
    // mint's current transfer fee.
    return buildPaymentRoute(ctx);
  },
});
// Compile plan.instructions unchanged, using flashLiquidationV0Transaction()
// with the necessary address lookup tables, then simulate, sign and submit.
```

Settlement compares the repayment vault's balance increase with
`quote.payment`, so a Token-2022 debt mint's inbound transfer fee comes out of
whatever the route sends. The route context and the returned plan carry
`requiredPaymentGross`, the transfer that credits `requiredPaymentCredit` under
the fee in effect at `paymentTransferFee.epoch`. It equals
`requiredPaymentCredit` for a mint without a transfer fee and is zero for
`duskAmm` settlement. A fee announced for a later epoch is not included:
rebuild the plan if the epoch changes before execution. Settlement refunds any
excess to the buyer, less the refund's own transfer fee.

`settlement: "duskAmm"` instead sells the flashed collateral in the paired settle,
with debt principal netted internally and no escrow-payment instruction. The
buyer must retain the flashed collateral until settle. Its return transfer can
incur another collateral token fee. Settlement rejects an AMM quote that cannot
fund the fixed obligation; it never silently debits the owner's wallet.
Either venue settles fresh public interest into an active hLP, so the settle
instruction defaults to the current market's hLP accounts (none while no hLP is
active). If the route changes active hLP accounts, pass the complete final-state
account list through `settleRemainingAccounts`.

`previewEmergency()` and `buildEmergency()` accept `collateralDebit` and `full`
(default `true`).

Emergency internal settlement uses **symmetric EMA price and the depth EMA capped
at the live depth** (since 3.1.2), with the market's
concentration. Depth that leaves lowers the settlement at once; depth that
arrives counts only as the EMA follows it. Both preview and settlement report
`referencePriceE18` (debt per collateral at `PRICE_SCALE`) and `referenceDepthNad` (normalized
curve depth, not TVL). `buildEmergency()` also returns these as bigint
`reference.priceE18` / `reference.depthNad`. `swapOutput` is the debt value credited
by this inventory settlement; it is not a live-spot execution quote. The pool
receives real collateral and reduces the loan, with funded cash payouts and real
hLP reconciliation. Normal flash routes, including `settlement: "duskAmm"`, retain
their venue's executable quotes.

The full fee schedule remains: launch price and divergence use the reference
curve; volatility uses the existing accumulator and decay. Thus changed fee
history can change net proceeds even when price/depth EMAs are unchanged. Live
spot is not substituted into reference sizing or the full-sale check; live
depth only caps the depth EMA.
Use a fresh preview and simulate the complete transaction. The returned reference
is not a lock; the builder's minimum-output/reward arguments still apply.

Since 3.1.4 emergency settlement is the write-off path for
bad debt: it opens only when the position is insolvent at the EMA price
(collateral value at most the debt) and settles the whole position; a partial
(`full: false`) is rejected with `InvalidArgument`, a solvent position with
`PositionNotLiquidatable`. It needs no outside liquidity, and anyone can call it
for the caller reward. Junior absorbs first only what the collateral leaves
unpaid at the EMA price, with that reward; the rest of the write-off, the
reference curve's impact, is matched by the collateral the pool takes in and is
shared by every LP. Solvent positions liquidate through flash routes only.

### Close factor (keepers)

Flash liquidation runs in partials of at most half, and closes in full only
when a half cannot help. There is no recovery target and no proof over fill
sizes.

| Path | Partial | Full close allowed when |
|---|---|---|
| Flash | burns at most half the debt shares; a larger `maxRepayment` is clamped | EMA-insolvent, or the half-debt partial at the ramp discount cannot improve health |
| Emergency write-off (EMA-insolvent) | none | always, whole position |

Keeper loop for one position:

1. `preview({ maxRepayment: U64_MAX, full: false })` quotes the largest flash partial.
2. If it rejects for any reason (`LiquidationDoesNotImproveHealth`, or
   `LiquidationRepayTooLarge` on a one-share position), `preview({ full: true })`
   quotes the full close. If no flash route can pay for an EMA-insolvent
   position, `buildEmergency()` writes it off.
3. Execute, then read health again: one partial may leave the position still
   liquidatable but healthier, so repeat until `previewHealth` is no longer eligible.

"Improves health" means debt per unit of collateral value falls, with
maintenance held at the starting rate: a leverage position's lower tier after
a fill does not count. `health_after` in a quote still shows the real rate.

A partial executes at exactly the ramp discount
(`liquidationIncentives(...).maximumBuyerDiscountBps`). It improves health only
while equity exceeds about (3% + discount) / 1.03 of collateral value: about
4.8% at 7% maintenance. Below that, a partial would lower health, so the full
close opens. Near that line a sequence of partials can take most of the
position; that is the price of a fixed cap at thin margins. The full close is
judged at the half fill alone: on positions of a few dozen atoms, rounding can
refuse the half while a slightly smaller fill would still improve health, and
the full close is then allowed. See `docs/LIQUIDATION_CLOSE_FACTOR.md` in the
program repository for the rationale and the audit history.

Both builders use their respective on-chain previews; do not infer permission
from the incentive helper. An accepted full `previewEmergency` quote does not
authorize a full ordinary flash fill, or the reverse.

`previewBorrowPosition` reports `maxRepayAmount` per debt side: the repayment
of the flash liquidation the position allows now. It is the full close's
repayment when a full close is allowed, otherwise the close-factor partial's,
and zero when the position cannot be liquidated. Since 3.1.1 (a program fix);
before, it reported the legacy lending rule, which the program no longer
executes.

Builders return unsigned instructions and owner-owned payout accounts. Prefix
instructions belong in the builder request: inserting instructions afterwards
invalidates the bound settle index. Helpers include ATA setup, a 256 KiB heap,
a 1.4M compute-unit limit and required hLP accounts. A compute-unit limit supplied
in the prefix overrides the default; set the priority price there as needed.
The session closes at settle. Its payment token account persists for reuse,
including withheld Token-2022 fees. Preexisting token donations do not count as
payment; settlement refunds the account's whole balance to the buyer.

The 0.5%–5% ramp sets the buyer discount from current health. Flash partials
and full closes both execute at exactly that discount; read it from
`quote.rates.buyerDiscountBps`. The legacy helper field `buyerDiscountBps`
remains a deprecated alias for `maximumBuyerDiscountBps`.

Market creation has no minimum remaining-debt setting. Partial `maxRepayment`
requests retain at least one debt share and are clamped to the close factor;
small remainders are allowed when the fill improves health. Preview acceptance
does not reserve liquidity or guarantee keeper profitability. Simulate the
complete transaction.

`LIQUIDATION_POLICY.recoveryBufferBps` and `liquidationHealth(...).recoveryTargetReached`
were removed with the recovery target; use `closeFactorBps` and
`liquidationCloseFactorCap`.

`liquidationHealth`, `liquidationIncentives`, `liquidationFee`,
`liquidationCloseFactorCap` and `liquidationLossAllocation` use integer atoms
and mirror the policy arithmetic. They do not replace the on-chain execution
preview. Incentives depend only on current health; there is no time ramp or
stored distress episode. `liquidationIncentives` takes only the health input.

Indexers should consume `FlashLiquidationBegun`, `FlashLiquidationSettled`,
`EmergencyLiquidationSettled`. AMM settlement also emits
`SwapExecuted`; external purchases do not generate Dusk swap volume. For emergency
settlement, its start price/output describe the reference-priced debt offset;
its final reserve/spot snapshots describe the actual pool. Correlate it with
`EmergencyLiquidationSettled` rather than treating it as a live execution quote. Collected
interest retains `BorrowInterestPaid`/referral events. A terminal settlement
clears the debt leg but leaves position rent to the existing owner cleanup path.
`previewBorrowPosition` reports `liquidationHealth`, `liquidationRates` and
`liquidationDistress`; obsolete auction penalty and repayment-cap fields are gone.

## Install

```bash
npm install @omnipair/dusk-sdk@next
# or
yarn add @omnipair/dusk-sdk@next
```

A version reaches npm once the programs it describes are deployed. Its dist-tag
names the deployment: `next` and `devnet` follow devnet, and `latest` moves only
with mainnet releases, so until the first one it still points at the early
2.0.2 build. Pin an exact version, such as `2.16.0-next.20261102`, to match one
deployment's program interface. Maintainers publish by tagging the deployed
commit, as described in [Publishing the SDK](../../scripts/v2/README.md#publishing-the-sdk).

## Dusk Client

```typescript
import { AnchorProvider } from "@coral-xyz/anchor";
import { Connection } from "@solana/web3.js";
import { Dusk } from "@omnipair/dusk-sdk";

const connection = new Connection(process.env.SOLANA_RPC_URL!, "confirmed");
const provider = new AnchorProvider(connection, wallet, { commitment: "confirmed" });

const dusk = new Dusk({
  provider,
  indexerBaseUrl: "https://api.indexer.omnipair.fi/api/v1",
});
```

The client is intentionally split by source of truth:

- `dusk.write`: Anchor instruction, transaction, and RPC builders.
- `dusk.get`: PDA helpers, direct RPC account fetches, and typed simulation previews.
- `dusk.fetch`: historical/indexed HTTP API methods.

For a deployment other than `DUSK_PROGRAM_ID`, pass `programId` (and
`leverageDelegateProgramId` for its delegate build). Every builder and reader
derives Dusk PDAs under its own program's ID, `dusk.get.pda` included, and
`dusk.orders` acts on that deployment's leverage positions. Standalone
`DuskLeverageOrders` and `DuskProtectionOrders` take the Dusk program ID as
their second constructor argument. The exported `derive*Address` helpers and
the module-level `pda` default to `DUSK_PROGRAM_ID`; pass the program ID as
their last argument for another deployment.

## Write Instructions

```typescript
const ix = await dusk.write.swapInstruction(
  {
    exactAssetIn: amountIn,
    minAssetOut: minAmountOut,
  },
  {
    market,
    accounts: {
      futarchyAuthority,
      trader,
      assetInMint,
      assetOutMint,
      reserveInVault,
      reserveOutVault,
      traderAssetInAccount,
      traderAssetOutAccount,
      tokenProgram,
      token2022Program,
    },
  }
);
```

`swapBuilder(...)`, `swapInstruction(...)`, `swapTransaction(...)`, and
`swapRpc(...)` fetch the market before building the swap and fill in the
account map's `market` from the `market` option. Whenever either hLP
side has nonzero supply or residual exposure, they prepend the canonical
three-account prefix exactly once: `[srLP mint, base hLP srLP vault, quote hLP
srLP vault]`. Caller-provided remaining accounts remain after that prefix.

The write client supplies the canonical event-CPI authority and Dusk program
accounts for instructions that emit CPI events.

`write.builder(...)`, `write.instruction(...)`, `write.transaction(...)`, and
`write.rpc(...)` expose the same generic path for every Dusk instruction in the
IDL. Arguments and accounts are typed per instruction name from the IDL
(`DuskInstructionArgs<"borrow">`, `DuskInstructionAccounts<"borrow">`), and the
same rules are checked at run time before anything is encoded:

```typescript
await dusk.write.instruction(
  "borrow",
  { borrowAmount: 1_000n, minDebtAmountOut: 990n, minLiquidationCfBps: 7_500 },
  { accounts: borrowAccounts }
);
```

A misspelled, missing or wrongly typed field, an unknown enum variant, a fixed
array of the wrong length, or an account name the instruction does not declare
throws `DuskInstructionInputError`, which names the instruction and the field.
Integers of 64 bits and wider accept BN, bigint, a safe-integer number or a
decimal string. An `Option` field may be `null` or left out. An account Anchor
cannot resolve on its own is required. That includes a PDA whose seeds read its
own data, such as `market` and the position accounts on most instructions:
Anchor cannot derive it, even when it lists a relation. The composite builders
(`swapInstruction`, `depositSingleSided`, `referredBorrow` and their siblings)
take their amounts as `bigint | number | string` and fill in the accounts they
derive or take as options, such as `market`. An account map may still name one;
the composite's value wins.

### Leverage-delegate orders

Take-profit and stop-loss exits, limit entry orders, hLP orders and protection
orders live in the leverage-delegate program. `dusk.orders` builds exits with
`createOrderInstruction` and `cancelOrderInstruction`, and every delegate
instruction through the same generic path as `dusk.write`:
`orders.method(...)`, `orders.builder(...)`, `orders.instruction(...)`,
`orders.transaction(...)` and `orders.rpc(...)`.

An hLP order executes only with both vaults' settlement accounts first in its
remaining accounts (the srLP mint, then the base and quote vaults' srLP accounts,
the prefix `dusk.write` passes for hLP deposits), so its trigger and exit both
settle the vaults' funding first; without them it fails
`HlpSettlementAccountsRequired`. Such an execution settles twice, in its trigger
and in its exit: it measured 300k–572k compute units with little unpaid funding
(more with both vaults on a concentrated curve) and up to 1.23M on native markets; budget the full 1.4M. On an oracle-guided
market with weeks of unpaid funding it can pass 1.4M; send any swap first, which
settles the funding. A settling hLP protection exit measured up to 1.18M (native)
and 1.395M (oracle-guided). `DuskProtectionOrders.executeInstruction` passes the same prefix for every
hLP protection order, which the delegate requires too, so its exit settles the
funding first as well. `executeTransaction` wraps it with a 1.4M compute-unit
limit and a 256 KiB heap frame, as margin: the delegate allocates from the frame
the transaction requests, and an execution that leaves debt on an oracle-guided
market ran within the default 32 KiB.

`executeTransaction` is a legacy transaction, which cannot always hold the
execution. Paid by the keeper, a referred hLP repayment on an oracle-guided market
that reads two price feeds comes to 1,236 bytes, over Solana's 1,232. A fee payer
other than the keeper adds 96 bytes (a signature and a key), which puts more
executions over, on native markets too: a referred hLP repayment there takes
1,266 bytes. `executeVersionedTransaction` takes the parameters and accounts of
`executeTransaction`, then options (a recent blockhash, an optional fee payer
that defaults to the keeper, active lookup tables, an optional compute-unit
price), then the remaining accounts. It returns the legacy form when that fits,
and otherwise a v0 transaction that loads accounts from the tables. It throws
`DuskTransactionSizeError`, with the size, when neither fits.
`protectionExecutionLookupTablePlan` lists the accounts of the execute
instruction but its signer, for a table that later executions of the order
reuse; it builds the instructions and sends nothing.
The caller submits them, pays the table's rent and waits one slot. With that
table the referred two-feed repayment takes 342 bytes.
`serializedTransactionSize` counts any message's signed size without
serializing it.

```typescript
const protection = new DuskProtectionOrders(delegateProgram);
const executeInstruction = await protection.executeInstruction(params, accounts);
const plan = protectionExecutionLookupTablePlan({ payer: keeper, recentSlot, executeInstruction });
// Send plan.createInstruction and plan.extendInstructions, wait one slot, then:
const table = (await connection.getAddressLookupTable(plan.address)).value!;
const tx = await protection.executeVersionedTransaction(params, accounts,
  { recentBlockhash, lookupTables: [table] });
```

`DuskFeeOrders` builds fee orders ([fee orders](../../docs/fee-orders.md)),
which reinvest an LP's srLP fees or convert them to one token by the owner's
rule. `createInstructions` returns everything an owner signs to open one: the
order's token and yield accounts, both srLP yield recipients pointed at the
order, then `createFeeOrder`; send them in two transactions.
`updateInstruction` replaces the rule and `cancelInstruction` closes the order
and returns its rent. A keeper calls `executeVersionedTransaction` with the
order, its own key and a recent blockhash; a reinvest on a market with hLP
capital needs a lookup table, which `feeOrderLookupTablePlan` prepares like
the protection plan above.

```typescript
const fees = new DuskFeeOrders(delegateProgram);
const open = await fees.createInstructions(market, owner, {
  action: FEE_ORDER_ACTION.reinvest, minClaimQuote: 1_000_000n, minIntervalSlots: 216_000n,
  maxSpotEmaGapBps: 100, slippageBps: 150, keeperFeeBps: 50,
});
const tx = await fees.executeVersionedTransaction(order, keeper, { recentBlockhash, lookupTables: [table] });
```

For leverage TP/SL, set `triggerPriceE18` to the symmetric EMA threshold in
whole debt tokens per collateral token, at `PRICE_SCALE`. Set `minOwnerPayout`
to the minimum net credit in raw debt-token units after repayment and fees.
The selected slice still fills on the live AMM. An owner-signed
`updateLeverageOrder` can revise both limits.

```typescript
const ix = await dusk.orders.instruction(
  "createLeverageEntryOrder",
  {
    orderId,
    positionId,
    debtAsset: 1,
    depositAmount,
    protocolFeeDepositAmount,
    minMarginAmount,
    executorBounty,
    multiplierBps: 30_000n,
    limitPriceE18,
    minCollateralOut,
    expiryUnixTimestamp,
  },
  {
    accounts: { market, debtMint, collateralMint, ownerFundingAccount, fundingVault },
    remainingAccounts: transferHookAccounts,
  }
);
```

Arguments and accounts are typed per instruction from the delegate IDL
(`LeverageDelegateInstructionArgs<"createLeverageEntryOrder">`,
`LeverageDelegateInstructionAccounts<"createLeverageEntryOrder">`) and checked
at run time by the same rules as the Dusk path: leaving out
`protocolFeeDepositAmount` throws `DuskInstructionInputError` instead of
sending a zero fee deposit. Anchor fills in PDAs whose seeds it can compute,
the signer and fixed program accounts; transfer-hook and oracle accounts go in
`remainingAccounts`. A new order's PDA comes from the arguments, but an
existing order's is seeded by its own data, so every instruction that acts on
one takes `order`. `DuskProtectionOrders` checks its inputs the same way. Its
`closeInstruction` closes a cancelled protection order whose yield has been
harvested and returns the rent of the order and its custody accounts to the
sponsor.

Both programs' aliases apply IDL-generic types that accept any Anchor IDL
type, such as `DuskIdl` or `LeverageDelegateIdl`:
`ProgramInstructionArgs<Idl, Name>`, `ProgramInstructionAccounts<Idl, Name>`
and `ProgramDefinedInput<Idl, TypeName>`.

Closing a position leaves its other exit orders behind: a stop-loss that fills
leaves the take-profit beside it, holding its rent. Once the position account
is closed, anyone can close such an order with `closeOrphanedOrderInstruction`
and the rent returns to the order's owner. While the position is open, or holds
a parked payout, only the owner can cancel its orders.

### Leverage funding

Leverage positions accept margin only in the debt token: USDC for a META long,
META for a META short. `buildOpenLeverageInstruction` swaps the credited margin
plus borrowing into the opposite token held as collateral. `closeLeverageInstruction`
sells exposure, repays the debt and returns the residual in the debt token.
An application can swap a different wallet token into the required funding token
before opening; the protocol has no optional collateral-funded mode.

### Position actions

See [the position action contract](../../docs/LEVERAGE_POSITION_ACTIONS.md) for
amount units, rounding and the six agreed controls. All sizing is in the debt
token on both market directions; neither token needs to be a stablecoin.

- `increaseLeverageInstruction`: borrow and buy, with no wallet funding.
- `addToLeverageInstruction`: swap `marginAmount` (gross debt-token funding) plus
  `debtAmount` into held collateral. Select leverage for the whole resulting
  position; `planLeverageIncrease` defaults to its current leverage.
- `addLeverageMarginInstruction` / `repayLeverageInstruction`: repay debt without
  swapping held collateral. No standalone margin withdrawal is supported.
- `decreaseLeverageInstruction`: sell collateral into repayment, including full
  repayment to 1x. `maxSurplusOut` defaults to zero and explicitly bounds any
  gross surplus returned to the owner's debt-token account.
- `closeLeverageInstruction`: `closeBps` selects a proportional owner partial
  close; omit it for a full close. `minAmountOut` is net wallet receipt.

`leverageActionMetrics`, `planLeverageIncrease`, `planLeverageDecrease`,
`planLeverageRepayAll`, `leverageRepaymentQuote`, `leverageCloseSlice` and
`leverageClosePercentage` support linked controls with bigint arithmetic.
Sizing callbacks must use same-snapshot, fee-adjusted internal quotes. For a
final executable check, simulate the actual action:

```ts
const ix = await dusk.write.addToLeverageInstruction({
  ...positionAccounts,
  ownerDebtAccount,
  marginAmount: 100_000_000n,
  debtAmount: 200_000_000n,
  minCollateralOut,
});
const preview = await dusk.get.previewLeverageAction({
  market, leveragePosition, instructions: [ix], feePayer: owner,
});
// Review preview.walletFlows, preview.metrics, and preview.marginTerms.
// Simulation never submits or signs the transaction.
```

Metrics returned by this preview use the symmetric EMA, before any hypothetical
liquidation costs. They are not executable close payout or liquidation eligibility;
the actual action's wallet flows come from its simulated settlement events.

### Swap and LP Transfer Events

`SwapExecuted` records the market immediately after a completed trade: the
internal srLP supply and, per side, a `MarketSideSnapshot` with the spot price
and price EMA exactly as `preview_market` reports them for the same state and
slot, plus the swap-fee and interest growth indexes. `start_price_e18` is the
Base price actually used to quote that trade, after any pending controller
step. Swap events provide historical execution and post-swap observations;
they are not a continuous live-price feed. For a prospective quote, use
`preview_swap` with the intended input and current state rather than treating
the last event's post-swap spot as the next trade's starting price.

`LpTransferred` reports each srLP or hLP transfer through the Dusk transfer
hook as an ordinary CPI event. `buildLpTransferHookAccountMetas` includes the
event authority the hook needs. The program accepts only the current lists
(ten entries for srLP, eleven for hLP and junior) and rejects a hook call with
fewer than 15 accounts.
`buildLpTransferHookValidationAccountData({ ..., legacyLayout: true })`
still encodes the earlier seven-entry list for inspecting old fixtures; the
program does not accept it.

### Market operator

`dusk.operator` builds transactions without signing or submitting them. The
operator starts as the deployer. LP balances confer no authority in Dusk.
An external governance program may own the role using a signer PDA; its voting
and token economics remain outside the core program.

```typescript
import { feeParameterUpdate, createProposalMetadata } from "@omnipair/dusk-sdk";
const metadata = await createProposalMetadata({
  title: "Update swap fees", markdown, descriptionUri: "ipfs://pinned-description",
});
const announcement = await dusk.operator.announce({
  market, operator, payer, metadata,
  updates: [feeParameterUpdate(nextFeeProfile)],
});
// operator signs; a separate funded payer pays account rent.
const pending = await dusk.operator.proposal(announcement.proposal);
const verified = await dusk.operator.verifyDigest(pending);
// After pending.executeAfterSlot, anyone may execute within the window.
const execution = await dusk.operator.execute({market, proposal: announcement.proposal});
const cancellation = await dusk.operator.cancel({market, proposal: announcement.proposal, operator});
```

The announcement waits **4,752,000 scheduled slots** (maximum junior notice plus
one protocol day), then has a seven-day scheduled-slot execution window. There
is one current bundle per market. Replacing it restarts the full notice; stale,
executed or expired accounts may be closed to their original payer with
`dusk.operator.resolve`. Pending changes never lock LP receipts or exits.

To transfer authority, announce `nextOperator`; execution also requires
`acceptingOperator` to sign. A governance program accepts through CPI using its
PDA. An explicit all-zero next authority permanently renounces control; there
is no LP election or automatic deployer fallback. The monotonically increasing
nonce prevents reusing a closed announcement address. `announce` picks the
signer's domain: the owner's `nextNonce`, or `MANAGER_NONCE_FLAG |
nextManagerNonce` when the market manager signs.

Use `feeParameterUpdate`, `concentrationParameterUpdate`, `irmParameterUpdate`,
`emaHalfLivesParameterUpdate`, `dailyHlpFundingLimitParameterUpdate`, `outflowCapParameterUpdate`,
`centerControllerParameterUpdate` and
`trancheParameterUpdate` for the seven mutable families. The full
`riskLimitsParameterUpdate`, the hLP percentage alone and the absolute
outflow cap share the `DailyLimits` family. Choose one per proposal.
Updates are canonicalized and execute atomically.

```ts
const policy = riskLimitsParameterUpdate({
  maxHlpFundingBps: 1_250,
  overrides: { outflowCapBps: 750, outflowRefillHours: 6, hlpRefillHours: 6 },
});
```

This replaces the whole policy. Omitted or null overrides inherit their
defaults. Pass the current values to keep custom settings. The separate
hLP percentage is required, and zero stops new positive funding charges.
The [allowed combinations](../../docs/OUTFLOW_BREAKER.md#operator-settings-in-v21)
limit the daily refill as well as the burst. A nonzero global ceiling can
only tighten the market's outflow terms. The preview's legacy daily cap
fields report burst amounts.

The oracle
policy and initial APR cannot appear in an operator update. APR has a fixed 1%
floor, no selectable ceiling, and a 12-hour–30-day half-life. The centering update
contains only the adaptive minimum step; concentration always retains the
funded EMA controller.

A concentration update includes `rampDurationSlots` (default/minimum 432,000).
Positive targets obey the 0.1×–10× rule; zero-width transitions still require the
announced guarded ramp. Swaps lazily attempt intermediate geometry. A rejected
step leaves the existing curve usable and does not prevent repayment or exits.

`createProposalMetadata` / `uploadProposalMetadata` verify exact UTF-8 Markdown,
length and SHA-256 before building metadata. `tryFetchProposalDescription`
returns verified content or a warning. Render verified Markdown with sanitized
GitHub-flavored Markdown and raw HTML disabled. Description availability never
controls execution. `verifyDigest` reproduces the on-chain Borsh commitment
using the generated account layout.

Operator interest revenue is 0–50% of base interest, set at creation or changed
by a timed bundle. There is no operator swap revenue. The separate global
FutarchyAuthority markup is added on top of base interest. Each market closes
the old interval before adopting the latest global setting at its next checkpoint.
The stored `debt.*RateAtTargetNad` is base APR. Apply the market's cached
`protocolInterestMarkupBps` when displaying total borrower APR; the borrow
index already includes that markup, so do not add it again to indexed debt.
For $100 base interest, 30% operator share and 20% markup: LPs receive $70,
the operator $30 and the protocol $20; the borrower pays $120.

```ts
const claim = await dusk.operator.claim({market, assetMint, payer});
// For an earlier recipient, pass its sealed revenueEpoch.
```

Operator interest is credited when it accrues (`fees.ledger.operatorClaimable`)
and claimed from reserve cash as it allows; the rest stays claimable. A handoff
seals the interest already credited to the previous recipient in its revenue
archive; later accruals belong to the new one. `execute` returns
`setupInstructions` for a recipient archive when needed. Its `transaction`
already includes them; PDA forwarding must prepend them before forwarding
`instruction`. Neither claims nor swaps call the external governance program.

Virtual-reserve fields and signed debt/collateral event deltas use 128-bit
values. Keep decoded balances as `BN` or `bigint`; token transfer amounts still
use the unsigned 64-bit SPL domain. Extreme accrual saturates at the per-bucket
64-bit debt limit and advances its checkpoint without deferring excess
interest. This introduces no configurable APR cap.

See [operator policy and protection details](../../docs/MARKET_OPERATOR.md).

### Referral Interest Sharing

Futarchy first lists a referrer and configures its share of realized protocol
interest revenue:

```typescript
const configureTx = await dusk.write.configureReferralPartnerTransaction({
  authoritySigner: futarchySigner.publicKey,
  referrer,
  interestShareBps: 2_500,
  active: true,
});
```

The listed referrer may then designate the wallet that receives claims:

```typescript
const partnerTx = await dusk.write.setReferralRecipientTransaction({
  authority: referrer.publicKey,
  recipient,
});
```

The referred-action builders derive the partner and its per-market, per-mint
accrual account, initialize the accrual idempotently, and compose setup with the
debt-opening instruction:

```typescript
const { transaction, referralPartner, referralAccrual } =
  await dusk.write.referredBorrow(
    {
      borrowAmount,
      minDebtAmountOut,
      minLiquidationCfBps,
    },
    {
      payer: borrower,
      referrer,
      market,
      debtMint,
      accounts: borrowAccounts,
    }
  );
```

`referredOpenLeverage(...)` provides the equivalent leverage-opening flow and,
like `buildOpenLeverageInstruction`, puts the hLP accounts first while an hLP is active.
Existing borrow debt sides and leverage positions retain their bound partner on
later debt increases. The program snapshots the partner share, capped by the
current runtime maximum, when the binding is created. Deactivation or later
rate/cap updates affect new bindings only. Referral does not change requested
principal, position debt, interest, health, or liquidation terms.

When interest is realized, the partner accrues a governed share of the DAO's
interest revenue. Claims always pay a token account owned by the partner's
current recipient:

```typescript
const claimTx = await dusk.write.claimReferralInterestTransaction({
  authority: referrer,
  market,
  mint: debtMint,
  recipientTokenAccount,
});
```

`referralBindingInterestShareBps(...)` computes the admission-time capped share.
For a bound partner, `quoteReferralInterestShareWithCarry` quotes the commission
credited by a payment. Use the position's stored share and the
`pendingCommission` from the partner's accrual account for this market and debt
mint. For an ordinary repayment, the historical protocol earnings in Q64 are
the number of shares burned times the difference between the debt side's
`protocolBorrowIndexQ64` and the position's referral basis `indexQ64`, plus
the smaller of the basis's `extra` and the number of shares burned. Use the
basis immediately before repayment and the market index after interest accrual.
For a liquidation that cancels interest, scale those earnings by
`interestPaid / (interestPaid + interestCanceled)`, rounding down after multiplication.

```typescript
const { referralAmount, nextPendingCommission } = quoteReferralInterestShareWithCarry({
  interestPaid, protocolInterestRevenue, interestShareBps, earnedProtocolQ64,
  pendingCommission: referralAccrual.pendingCommission,
});
```

`protocolInterestRevenue` is the protocol revenue collected on this payment.
It caps how much the partner can receive now. For consecutive simulated payments
on the same accrual account, pass `nextPendingCommission` to the next quote to
carry both unpaid whole atoms and fractional commission. The legacy
`quoteReferralInterestShare` estimates commission from one payment's protocol revenue alone.
Referral claims are paid from the asset's reserve vault.

## Get On-Chain State

```typescript
const [market] = dusk.get.pda.market(baseMint, quoteMint, paramsHash);
const account = await dusk.get.market(market);

const swap = await dusk.get.previewSwap({
  market,
  assetInMint: baseMint,
  assetOutMint: quoteMint,
  exactAssetIn: amountIn,
});
```

Preview methods use Solana `simulateTransaction` and decode typed Anchor return
data. They replace the old log-parsing getter workaround.

Every typed market read, including `get.market`, `get.allMarkets`,
`get.programAccount("market", ...)` and the market fetches inside instruction
builders, accepts only `MARKET_LAYOUT_VERSION`. A market at any other layout
throws `DuskUnsupportedMarketLayoutError` instead of being returned as a
current market. `get.accountInfo` returns raw account bytes without that
check.

Available typed previews:

- `previewMarket(market)`.
- `previewSwap({ market, assetInMint, assetOutMint, exactAssetIn })`.
  Its `amountOut` is the output vault debit after Dusk trading fees.
  `outputTransferFee` is the fee withheld by the output mint at the simulated
  epoch, and `netAmountOut` is the recipient credit used by the swap's
  `minAssetOut` check. `grossAmountOut` equals `amountOut`: Dusk trading fees
  are paid in the input asset.
- `previewBorrowCapacity({ market, collateralAssetMint, debtAssetMint, collateralAmount, projectedBorrowAmount })`.
- `previewBorrowPosition({ market, borrowPosition, baseMint, quoteMint })`.
- `previewBorrowPositionCapacity({ capacityKind, market, borrowPosition, collateralAssetMint, debtAssetMint, collateralChange, projectedBorrowAmount })`.

`previewBorrowCapacity` exposes both the health-limited result of the on-chain
binary search and the final limit after the cash constraint. Borrows have no
daily limit, so `maxDebtByDailyLimit`, `dailyBorrowLimit` and
`dailyBorrowRemaining` are always `u64::MAX`, and a swap preview's
`compoundedFeeDebit` and `compoundingFeeBps` are always zero; the fields stay so
the preview layouts do not change:

```typescript
const capacity = await dusk.get.previewBorrowCapacity({
  market,
  collateralAssetMint: baseMint,
  debtAssetMint: quoteMint,
  collateralAmount,
  // Optional: quote CF and health terms for this requested principal.
  projectedBorrowAmount,
});

capacity.maxDebtByHealth;
capacity.maxDebtByCash;
capacity.maxDebt;
capacity.maxBorrowAmount;
capacity.maxCfBps;
capacity.liquidationCfBps;
capacity.projectedGlobalHealthContribution;
capacity.projectedGlobalMarketHealthBps;
capacity.projectedEffectiveExistingDebtNad;
```

For an existing borrow account, use `previewBorrowPositionCapacity` instead of
adding its debt to `previewBorrowCapacity`. The account-aware preview accrues
interest and replaces the account's own market-health contribution, using the
same calculations as the borrow and withdrawal instructions.

```typescript
const capacity = await dusk.get.previewBorrowPositionCapacity({
  capacityKind: "borrow",
  market,
  borrowPosition,
  collateralAssetMint: baseMint,
  debtAssetMint: quoteMint,
  collateralChange: new BN(0),
  projectedBorrowAmount: null, // Maximum additional draw; BN(0) means no draw.
});

capacity.existingDebtAmount;      // Accrued debt already owed.
capacity.maxBorrowAmount;        // Additional vault debit in borrow mode.
capacity.projectedDebtAmount;    // Existing debt plus the draw, with share rounding.
capacity.maxWithdrawAmount;      // Collateral vault debit in withdraw mode.
capacity.borrowAllowed;          // The requested draw is inside capacity limits.
```

Choose `capacityKind: "borrow"` for borrowing or `"withdraw"` for collateral
withdrawal. Only that limit is calculated; the other field is `null`. This keeps
the preview within the transaction compute budget at ordinary token scales.
Withdrawal mode permits only a zero or omitted projected draw.

`collateralChange` is a signed raw-unit delta: a positive value is the **net**
collateral credit after inbound transfer fees; a negative value is a vault
withdrawal debit. Invalid withdrawals fail the preview. A zero draw preserves
the position's issued liquidation factor; a draw quotes the terms of that draw.
Withdrawal capacity is measured after the collateral delta and before any
additional borrowing. Outbound transfer fees may reduce wallet receipts.

The instruction reads market and position accounts without persisting its
hypothetical changes, including when submitted with writable account metas.
Capacity does not replace transaction-time permission, reduce-only, token
account, referral, slippage, or fresh deployment checks.

## Fetch Historical Data

```typescript
const pools = await dusk.fetch.pools({ limit: 50, sortBy: "tvl", sortOrder: "desc" });
const activity = await dusk.fetch.poolActivity(market, {
  categories: ["swaps", "liquidity", "lending"],
  limit: 100,
});
const snapshots = await dusk.fetch.userPortfolioSnapshots(owner, "30D");
```

The indexer client wraps the Omnipair `/api/v1` routes for pools, stats, users,
positions, GeckoTerminal, CoinGecko, and CMC-compatible data. Use
`dusk.fetch.request(path, options)` for new or unwrapped endpoints.

## Raw Program Exports

```typescript
import {
  createDuskProgram,
  deriveMarketAddress,
  IDL,
  PROGRAM_ID,
  type DuskIdl,
} from "@omnipair/dusk-sdk";

const program = createDuskProgram({ provider });
```

`DUSK_PROGRAM_ID` is exported for integrations that prefer an explicit program
name over the generic `PROGRAM_ID` constant. Each `derive*Address` helper
takes an optional trailing `programId` that defaults to it, such as
`deriveMarketReserveVaultAddress(market, mint, program.programId)`.
`deriveLeveragePositionAddress` takes `namespaceAuthority` before the program
ID; pass the owner there for an owner-funded position. `duskPdas(programId)`
returns the `pda` helper set bound to another deployment.

### TypeScript and the IDL size

The Dusk IDL carries over 150 types. Anchor's `IdlTypes`, `IdlAccounts`, and
`IdlEvents` decode every type eagerly, several passes deep, which exceeds
TypeScript's fixed instantiation budget and fails with "Type instantiation is
excessively deep and possibly infinite" wherever `Program<Dusk>` or the
exported account and event types are used. This repository rewrites the
installed Anchor declarations with a lazily recursive decoder from
`scripts/patch_anchor_idl_types.js` during `postinstall`. Consumers that type
against `Program<Dusk>` need the same rewrite of
`@coral-xyz/anchor/dist/*/program/namespace/types.d.ts` until Anchor changes
the decoder upstream; the rewrite applies unchanged to Anchor 0.31 and 0.32.

## LP Mint Bootstrap

`initialize_market` takes three existing Token-2022 LP mints. Production builds
require their addresses to end in `srLP` (the srLP mint) and `hLP` (both hLP
mints). The SDK produces them as `create_with_seed` accounts of the creator,
so the creator is the only signer:

```typescript
import {
  createHookedLpMintWithSeedInstructions,
  grindMarketLpMintSeeds,
  lpMintRent,
  marketLpTokenNaming,
} from "@omnipair/dusk-sdk";

const seeds = await grindMarketLpMintSeeds({ base: creator }); // vanity.omnipair.fi
const rent = await lpMintRent(connection);
const srlp = await createHookedLpMintWithSeedInstructions({
  payer: creator, base: creator, seed: seeds.srlp.seed, mint: seeds.srlp.mint,
  decimals, mintAuthority: market, transferHookProgramId: PROGRAM_ID, lamports: rent,
});

const naming = marketLpTokenNaming({ baseSymbol: "META", quoteSymbol: "USDC" });
// naming.srlp      -> { name: "META/USDC srLP", symbol: "srME/US", description }
// naming.baseHlp  -> { name: "META hLP",      symbol: "hMETA", description }
// naming.quoteHlp -> { name: "USDC hLP",      symbol: "hUSDC", description }
```

`grindLpMintSeed` asks the vanity server for a seed with `owner` set to
Token-2022 and re-derives the address locally before returning it; a server
that ground the wrong suffix or owner is rejected. Use `lpTokenNaming` for
creation and corrections rather than ad-hoc strings. Pass names, symbols and URIs through
`initializeMarketInstruction`; `marketCreationLookupTablePlan` and
`marketCreationV0Transaction` build the v0 transaction once the lookup table is
active. The metadata JSON and images that
the URIs point to are produced by `scripts/lp-metadata/` in the dusk
repository.

The current operator can correct an active srLP, hLP or jrLP mint without
recreating a pool. `dusk.write.updateLpMetadataInstruction({ market, operator,
lpMint, metadata: { name, symbol, uri } })` validates the strings and derives
the canonical Metaplex account. Only that metadata account is writable; the
market and mint remain read-only. The operation preserves update authority,
royalties, creators, collections, uses and mutability. Managers cannot sign it,
and cosmetic corrections do not use the economic-change timelock.

## ESM Compatibility

This package ships strict ESM-compatible output. Relative module specifiers
include `.js` extensions in emitted files.

## License

MIT

## Token amounts and UI extensions

Dusk instruction amounts, token balances, and amount previews are raw integer
atoms (`BN`/`bigint`). The program supports Token-2022 group metadata,
`InterestBearingConfig`, and `ScaledUiAmount` on underlying assets. Group
metadata does not change settlement. Interest and UI multipliers change only
the displayed denomination; the SDK does not automatically apply them.

For these mints, dividing raw amounts by `10 ** decimals` alone is not a correct
wallet display. Use the Token-2022 program's `AmountToUiAmount` and
`UiAmountToAmount` instructions through RPC simulation with the current mint
state and clock. Refresh conversions after multiplier/rate updates or scheduled
changes take effect. Keep raw amounts as integers throughout transaction
construction; token-program UI conversion uses floating-point arithmetic and
must not be used as a lossless accounting round trip.

Dusk prices and price limits use fixed mint-decimal units at `PRICE_SCALE`
(exported by the SDK and read from the IDL), independently of UI multipliers.
Prices are u128: keep them in bigint or BN, never a JavaScript number. Convert UI prices at the client
boundary as well: if raw-decimal price is quote per base, displayed price is
`price * quote_display_multiplier / base_display_multiplier`. Interest-bearing
mints have a time-dependent display factor. Existing orders keep their original
raw price limits when the issuer changes the display. A display increase alone
does not create collateral or Dusk yield.

The token extension semantics are described in Solana's
[scaled UI amount](https://solana.com/docs/tokens/extensions/scaled-ui-amount) and
[interest-bearing token](https://solana.com/docs/tokens/extensions/interest-bearing-tokens)
documentation.

## Shared virtual-book previews and simulation context

Use `dusk` for a `Dusk` client instance. The SDK owns native preview construction,
account decoding, concentration sampling, cumulative quote batching, and
fee-inclusive depth projection:

```ts
const snapshot = await dusk.get.previewVirtualBook(market, {
  minContextSlot: verifiedSlot,
  groupingBps: 10,
  signal,
});

// snapshot.book contains bid/ask prices, cumulative sizes, fees, and surcharge.
// snapshot.slot / firstQuoteSlot identify the actual simulation banks.
// snapshot.observedAt is the first request's start time, not delivery time.
// snapshot.account is the accrued market returned by simulation.
```

Levels are bands of a fixed price grid through the market's sticky centre,
`centre × (1 + grouping)^k`, not steps from the mid. A trade smaller than the top
band trims that level and leaves every deeper level's edges in place; the grid
moves only when the centre recentres. The top level on each side is the part of
its band the mid has not crossed, folded into the next band when it is under a
tenth of a step. `book.step` remains the nominal level width at the mid.

These display previews use confirmed banks. Supported groupings are 5, 10, 25,
50, and 100 bps. `levels` sets the price levels a side, 1 to 50 (12 by default).
A capture uses one market preview and one swap preview per level, in batches of
four (one per batch on oracle-guided markets): six batches at the default. Batches
must agree byte for byte on market, mint, authority, and oracle account state,
and on the epoch. Parallel simulations can reach confirmed banks a few slots
apart, so their Clocks may differ by up to eight slots, provided nothing the Clock
drives moves the quotes: no concentration ramp is active, launch fee windows are
over unless the Unix timestamps match, the centre is unchanged, and start prices
and volatility surcharges agree within one part per million. A capture that
fails these checks throws `Market depth changed during native previews` or
`Market depth price changed during native previews`; refresh the capture to retry.
Output amounts include
Token-2022 transfer fees at the simulated epoch and the program's size-dependent
fees. Depth is display data; use a fresh preview for a user's exact transaction.

Applications that bracket each stage with their own deployment checks can call
`dusk.get.previewVirtualBookSnapshot(market, options)` and
`dusk.get.previewVirtualBookQuotes(snapshot, options)` separately, then
`projectDuskVirtualBook(quotes)`. `previewVirtualBookBatch(snapshot, requests,
options)` is available for one to four explicit cumulative inputs.

For other preview workflows, retain full RPC provenance instead of only return
data:

```ts
const result = await dusk.get.simulateWithContext([previewInstruction], {
  minContextSlot: verifiedSlot,
  accounts: [market, baseMint, quoteMint],
  signal,
  timeoutMs: 10_000,
});

result.context.slot;   // Actual RPC simulation slot.
result.value.accounts; // Ordered post-simulation accounts from that bank.
result.value.returnData;
result.value.logs;
result.observedAt;
```

The existing `get.previewSwap` and other decoded preview APIs remain compatible.
The SDK does not select deployments, attest program binaries, schedule refreshes,
set cache expiry, coordinate database locks, or stream to subscribers. Those
remain application responsibilities; validate deployment identity before and
after a capture. Cancellation and timeout bound the caller's wait; they do not
necessarily cancel an RPC request already sent over the transport.

### Mutable transfer-fee notice monitoring

```ts
import { DuskLiquidations, transferFeeCredit } from "@omnipair/dusk-sdk";
const liquidations = new DuskLiquidations(program, keeperPublicKey);
const notice = await liquidations.transferFeeNotices({
  market, position, kind: "leverage", debtAsset: "quote",
});
// Each mint and Clock were read from the same RPC bank.
console.log(notice.slot, notice.epoch, notice.collateral.phase);
const actualReceipt = transferFeeCredit(grossCollateral, notice.collateral, "effective");
const healthCredit = transferFeeCredit(grossCollateral, notice.collateral, "liquidation");
```

`fetchTransferFeeNotices(connection, mints, { minContextSlot })` also supports
1–99 mints per coherent request. Monitor both debt and collateral mint
`refreshKey`s and poll epochs even when mint data does not change. `nextRecheckEpoch`
is the next notice/activation boundary, not an instruction to wait until then.
A change or cancellation invalidates prior health/payment estimates. Refresh the
on-chain flash/emergency preview and simulate the complete transaction before
signing; these helpers do not prove eligibility or promise a fill. Use effective
fees for actual transfers, never a pending fee as a current payment fee.

See [the fee policy and keeper rollout dependency](../../docs/mutable-transfer-fees.md).
#287160 has implemented notice-window mitigation; timely confirmed keeper execution
remains an operational assumption. Fee-authority revocation is not a missing
agreed fix.

### Spot inventory and two-token hLP exits

`previewSwap` includes `maturityFeeDebit` and `inventoryFeeDebit` (base
and quote vault order). The divergence field already includes both.
The inventory amounts accrue directly to the exposed vaults. Use
`hlpSpotPosition(market.hlpFundingLimit, "base")` or its quote equivalent
to read signed base and quote atoms. The old daily usage fields now store
versioned inventory and must be read through this decoder.

1. Call `DuskHlpLiquidations.previewExit({market, targetAsset, hlpAmount})`.
   Read `targetNet` and signed `oppositeNet` in their own mint atoms.
2. Call `DuskWrite.withdrawSingleSidedInKind` with the normal withdrawal
   options. Include `ownerOppositeAccount`, `minTargetAmountOut` and
   `minOppositeNet` in the amount parameters. Positive means tokens
   received. A minimum of -100 allows at most 100 atoms to be debited.
   The owner must have that token if a payment is required. Both bounds
   apply after transfer fees.
3. The legacy one-token exit requires zero opposite settlement. A paid
   paired purchase via `buildFlash` can clear both vaults before a legacy
   exit. Always preview the resulting exit again if the state changes.

### hLP funding capacity

Use `dusk.get.previewHlpDepositCapacity({ market, baseMint, quoteMint, targetHlpMint })`
to read the native entry status and gross/net funding ceilings. It accrues the
market in a read-only simulation and settles the existing hedge in memory
before reporting remaining funding capacity. Deposits use the same canonical
srLP ownership and indexed-debt reconstruction as swaps, settling both vaults
atomically with the entry. Existing hLP shares are priced at their current
NAV. Public interest credited to a vault is netted against the funding it owes
in the same asset at accrual and the rest is published to its holders, so hLP
NAV carries no unpaid coupon.

`dusk.write.depositSingleSided` and `dusk.write.withdrawSingleSided` supply the
canonical backing-vault settlement prefix, a deposit including on its first
deposit. An exit with it settles the funding the vaults owe before it pays out, as
a swap does, so it never sells on the curve for that funding. An hLP order's
trigger preview marks the signed position. The hLP daily admission quota
is retired on this branch. The legacy funding-limit update still decodes,
but its percentage no longer gates deposits. The preview follows the
indexed debt cash ceiling and entry conditions. Pass
`marketSnapshot` with the same coherent market snapshot used for the other
accounts to avoid another market read. Its returned transaction includes a
256 KiB heap and a 1.4M compute-unit limit for settlement. When composing a
transaction with your own budget, use `setupInstructions` and `actionInstruction`
instead. Low-level instruction builders must supply the settlement prefix
themselves, before token-hook and oracle accounts.

The first deposit into a side with no receipts must borrow at least one atom
of the opposite asset, or it fails `HlpFirstDepositTooSmall`. On such a side the
preview also reports `minFirstDepositNet` and `minFirstDepositGross`: two
opposite atoms' worth at the reserve ratio behind the funding ceiling, after the
recenter-bucket premium and the settlement rounding. Both are zero once the side
has receipts. The exact boundary can be lower, so simulate the deposit for
amounts below the quote.

An hLP deposit first pays settlement rounding to the other vault when it is live:
one atom of that vault's target, valued in the deposited asset (one or two atoms
on a 6-decimal pair). A deposit no larger than that fails. Swaps and leverage
trades on a market with hLP pay each live vault the same, but only when its part
of their own fee is too small to cover it, so an ordinary trade pays nothing.
`previewSwap` runs the same transition: its `amountOut` is net of the payment,
and `reserveCredit` minus `amountInForQuote` can exceed the fee fields by it.

A vault's srLP is whole shares. What is left of one is credited to the vault's
holders as interest, so an hLP yield account can show an atom or two of interest
after any trade, and more where one srLP share is worth many atoms.

`Ready` and the capacity ceiling do not guarantee execution for every amount.
Simulate the completed deposit transaction to check rounding, cash custody,
transfer fees and slippage. Under concentration, an opposite-token-neutral
hLP need not have a literal 2x gross-value/equity ratio.

### hLP exits beside an emptied pool

When ordinary srLP is down to the locked minimum beside the hLP vaults and
funding has accrued, the funding settlement an exit runs first has no ordinary
inventory to take the funding from. `withdrawSingleSided` then fails with
`InsufficientLiquidity` (`DenominatorOverflow` without the vaults' srLP
accounts). The program keeps this rule. An srLP deposit of about the funding
owed in each asset lets the exit through, and the holder takes the deposit back
in the same transaction, at the mark.

`dusk.hlpExits.buildExit(params, options)` builds that transaction. It takes
`withdrawSingleSided`'s arguments plus `recentBlockhash`, reads the market and
`previewMarket`, and plans with `planHlpExitUnblock`: the deposit is needed when
either asset's ordinary inventory is below `marginBps` (default
`HLP_EXIT_UNBLOCK_MARGIN_BPS`, two times) of the funding the vaults owe in it.
The transaction is then `addLiquidity` of the planned deposit (paired at the
curve reserves, checked with `previewAddLiquidity`), the exit, and
`removeLiquidity` of exactly the srLP the deposit was quoted to mint, under a
1.4M compute-unit limit and a 256 KiB heap; the owner's srLP account is created
if missing. When the deposit is not needed, it is the plain `withdrawSingleSided`
exit, unchanged. The result has `plan`, `exit`, `unblock` (the deposit quote,
the srLP burned, the withdrawal floors) and a `VersionedTransaction`: legacy
when it fits, else v0 over `lookupTables` (`hlpExitLookupTablePlan` makes one
from `buildExitInstructions`). It never signs or sends.

- The owner must hold the deposit in both tokens (`unblock.deposit` transfer
  amounts). It comes back tilted toward the exit's target by the funding the
  exit settled. At the mark it loses only the rounding: at most an atom of each
  token on the deposit and on the withdrawal (two quote atoms measured).
- Withdrawal floors: each side's credit less the funding owed in it, with 10%
  accrual headroom, less the deposit's share of any vault residual the exit's
  rebuild settles (`hlpExitResidualAllowance`), less `slippageBps` (default
  1%). `minBaseOut` and `minQuoteOut` replace them.
- `srlpSlippageBps` (default 0) lowers the deposit's srLP floor. The withdrawal
  burns that floor, so up to the difference can stay with the owner.
- A reduce-only market or a frozen vault refuses srLP deposits
  (`plan.unavailable`); the builder throws there.
- The withdrawal counts against the outflow breaker like any exit.
- Measured in LiteSVM: 0.63–0.67M compute units on a CPMM market and
  0.87–0.90M on a concentrated one (a first-time srLP holder included), 1,113
  bytes as a legacy message.

### Interest accounting and claims

Borrower interest is credited to holders when it accrues, through per-lane
growth indexes: ordinary srLP `fees.interestGrowthIndexQ64`, junior
`fees.junior.interestGrowthQ64`, and each hLP vault's per-asset interest index.
Claims are paid from the asset's reserve vault, limited by its reserve cash;
whatever cash cannot cover stays claimable. There is no interest vault, no
funding step and no catch-up transaction.

`marketInterestLedger(market, asset)` reads one asset's `fees.ledger` as
bigints: recognized public and hLP-funding interest, `credited` (unclaimed
holder, seed and operator interest), `protocolUnpaid`, `operatorClaimable`,
`protocolPending` and `deficit`. `credited` can exceed reserve cash. A nonzero
`deficit` is a loss beyond LP capital; while either asset has one,
`addLiquidity` and `depositSingleSided` fail with `InterestDeficit`.

`interestGrowthIndexQ64({ market, kind, asset })` returns the index a holder
checkpoints against (pass the decoded cohort for a retired junior generation
or hLP cohort). `claimableInterest({ yieldAccount, lpBalance, growthIndexQ64 })`
returns the full `u128` entitlement, including junior escrow receipts.
`harvestableInterest` caps a single payout by the asset's `u64` reserve cash.
Any excess stays claimable after that harvest. The index covers interest up to
the market's last accrual; harvest accrues first, so the paid amount can be
slightly higher. `accrueGrowthQ64` is the underlying fixed-point step.

The protocol share is paid only from interest borrowers pay:
`quoteProtocolInterestShare` returns `floor(paid · protocolUnpaid / interest)`
for a payment against the same accrued ledger. `hlpFundingInterest(market,
asset)` is the opposite vault's indexed funding debt less its principal.
A direct `repay` or `addLeverageMargin` on a transfer-fee debt mint charges the
fee on the repayment only; interest cash stays in the reserve vault.

For transaction composition, use the yield client:

```ts
const plan = await dusk.yield.buildHarvest({
  market, owner, caller, kind: "baseHlp", asset: "quote",
});
// Simulate the complete plan.transaction before signing and sending.
```

`kind` accepts `srlp`, `junior`, `baseHlp` and `quoteHlp`. The builder reads
the owner's YieldAccount, respects its configured recipient and creates that
recipient's ATA if needed. Existing yield accounts are required. A harvest pays
swap fees in full and credited interest as reserve cash allows;
`YieldClaimed.interestRemaining` reports what stays claimable. Builders never
sign or send.

Leverage builders supply the canonical hLP settlement prefix while hLP is
active: `[srLP mint, base hLP srLP vault, quote hLP srLP vault, base asset mint,
quote asset mint, base reserve vault, quote reserve vault]`. The program reads
the first three; the leverage delegate recognizes all seven. Everything after
the first three is read as hook or callback accounts, so a raw
`delegatedCloseLeverage` must place only the three-account prefix before its
callback accounts. Market layout 24 stores every price, the price EMAs included, as a `u128` `*_e18` field at `PRICE_SCALE` (1e18), and includes the forfeited hLP principal units and the forfeited srLP units on each reserve side. Use the regenerated IDL.
Older snapshots are incompatible.

### Vault-wide hLP flash recovery

For a solvent vault, this is a **flash rescue** of its funding hedge. A positive
funding gap can be quoted before the 112.5% critical-stress marker. Ordinary
swaps can also earn a recovery bonus below that marker. The on-chain flash
quote caps the discount to retain positive vault value;
it may offer no discount for a tiny gap. A frozen vault can also quote a funded
rescue after its gap falls. Full flash closeout remains restricted to insolvency
at the current-slot symmetric EMA; the caller's fixed payment determines actual
flash recovery.

A gap that rounding alone can leave, a debt step and one srLP share's claim, opens
no rescue: `preview` then fails with `HlpNotLiquidatable`.

```ts
const quote = await dusk.hlpLiquidations.preview({ market, targetAsset: "base" });
const plan = await dusk.hlpLiquidations.buildFlash({
  market, targetAsset: "base", buyer,
  allowFull: false, // explicit opt-in is required for an insolvent full closure
  quote, // the reviewed quote bounds payment, collateral and principal write-off
  route: async ({ buyerCollateralAccount, repaymentVault, requiredPaymentCredit,
                  collateralMint, debtMint, collateralTokenProgram, debtTokenProgram }) => {
    // Return an external route, a Dusk swap, or explicit inventory payment.
    // Deliver requiredPaymentCredit NET atoms into repaymentVault; gross up
    // its incoming transfer fee. The quote already includes vault→reserve fees.
    return buildRecoveryRoute({ buyerCollateralAccount, repaymentVault,
      requiredPaymentCredit, collateralMint, debtMint, collateralTokenProgram, debtTokenProgram });
  },
});
// Compile plan.instructions with a prepared address lookup table when needed.
// Do not insert/reorder instructions: begin binds the exact settle index.
```

The helpers never sign, submit, or silently top up from the keeper's wallet.
The quote is current-bank only. `maxPayment`, collateral limits and
principal-loss caps protect the submitted plan against state drift. Neither
builder defaults the principal-loss cap. `buildFlash` takes `maxSocializedLoss`,
or the reviewed `quote`, which then also supplies the payment and collateral
bounds in place of a new preview. A quote caps the write-off at its own: zero
for a partial rescue, otherwise the vault's debt principal less
`borrowedClaim + reserveCredit`. `buildNativeCloseAndExit` requires
`maxSocializedLoss`. Prefix instructions must be supplied through
`prefixInstructions` before building.
An affected hLP cohort cannot mint/redeem between begin and settle; swaps and
independent market operations remain composable subject to cash and accounting
checks. The SDK's complete-plan simulator preserves bound instruction indices.
`HlpFlashSettled.loss` separates principal recovery,
principal writeoff and canceled interest; a partial recovery has an empty loss
allocation. Native `HlpTerminalLiquidated.socializedLoss` now denotes principal
loss only, with `interestCanceled` reported separately.

If an hLP vault has negative executable value, ordinary spot swaps continue.
Only that vault's automatic hedge is frozen; the opposite vault remains active.
`state.amm.frozenHlpMask` uses bit 1 for base hLP and bit 2 for quote hLP.
The frozen vault cannot make an ordinary withdrawal that leaves its deficit to
the other holders. A terminal close requires insolvency at the current-slot
symmetric EMA, so a spot-only price move cannot write off the vault. Native
recovery is then valued on the EMA-price, settlement-depth concentrated reference
curve with the configured fees; it does not use live spot reserves.

An eligible holder can build `hlpLiquidations.buildNativeCloseAndExit({ market,
targetAsset, maxSocializedLoss, exit: { hlpAmount, minTargetAmountOut: 0n, options } })`.
The helper places the permissionless native close before `withdrawSingleSided`
in one transaction; `options` are the
normal hLP withdrawal accounts and the owner signs. It burns the closed vault's
receipts for zero principal payout. The flash builder also accepts `exit`,
appending an owner-signed withdrawal after settlement. `exit.minTargetAmountOut`
is required: a solvent rescue's exit must set a positive floor, and zero is
accepted only after a full flash or native terminal close. A terminal quote
still requires `allowFull` and pays zero principal. A vault with only a
transient spot deficit must recover or receive funded rescue before its holders
can withdraw. Once its executable value recovers, a frozen vault can quote a
funded flash rescue even if its debt gap has fallen below the ordinary rescue
threshold; a fully covered gap uses a minimal zero-discount payment.

Spot swap previews use the same cash policy as execution. If paying all accrued
hLP funding interest would consume the cash needed for trader output or the
last reserve atom, Dusk requotes the swap while carrying both active hLP
funding-interest amounts on their indexed debts. That swap pays no hLP funding
interest and offers no hLP recovery bonus. A later swap with sufficient reserve
cash can settle the carried interest. The trader's output still requires
spendable reserve cash; this fallback does not create liquidity.

### Restarting after a terminal hLP close

When a terminal close leaves old hLP receipts outstanding, a new deposit needs
a fresh receipt mint. Create a zero-supply hooked hLP mint with the market as
mint authority, then call `write.rotateHlpCohortInstruction` with the old and
new mints, target side and Metaplex metadata. The old mint's transfer hook must
be initialized first; `write.initializeLpTransferHookInstruction` accepts
`tokenKind: "hlp"` when composing that setup without an RPC market fetch.
Initialize the new mint's hook, then deposit using the new mint. The other hLP
side and srLP mint do not rotate.

The old mint remains transferable but owns no new principal. Its holder yield
indexes are frozen in `deriveHlpCohortAddress(market, oldMint)`. A holder can
initialize an old mint's yield accounts with
`write.initializeYieldAccountsInstruction({ ..., retired: true })`, claim
funded yield through `yield.buildHarvest({ ..., retiredHlpMint: oldMint })`, and
burn old receipts with `write.burnRetiredHlpReceiptInstruction`. If the asset
has a Token-2022 transfer hook, pass its extra accounts as
`transferHookAccounts` to the harvest builder. Burning never forfeits yield
already checkpointed in the holder's yield accounts.

### srLP moves right after a loss event

After a write-off, a flash or terminal close, a bucket entry or a release, an
hLP vault holds a residual until a rebuild. While it does, Dusk refuses an srLP
entry or exit (and the junior seed compound and archive) that does not pass the
srLP mint and both vaults' srLP accounts first in its remaining accounts
(`HlpRebuildAccountsRequired`), until any swap rebuilds; with them the move
rebuilds the vaults first. `addLiquidityInstruction`,
`removeLiquidityInstruction`, `previewAddLiquidity`, protection order
executions, `DuskHlpLiquidations`' close and `dusk.tranches.compoundSeed` /
`initialize` add them whenever a vault is live (`write.hlpRemainingAccounts`),
ahead of any transfer-hook accounts you pass. Build these instructions through
the SDK, or pass the same prefix yourself.

## srLP, jrLP and hLP

`srLP` is the default senior claim. `jrLP` owns productive first-loss capital;
entering junior burns srLP and mints jrLP at their current values. `hLP` remains
a hedged position backed by senior liquidity and cannot enter junior. Public
interest credited to a vault first nets against the funding it owes; the rest
is credited to its holders.

```ts
const setup = await dusk.tranches.initialize({ market, payer });
// Sign and submit setup.transaction once for this junior generation.
const enter = await dusk.tranches.convert({
  market, owner,
  action: { kind: "enter", seniorAmount: 1_000_000n, minimumJunior: 990_000n },
});
// Sign and submit enter.transaction. Amounts are raw token atoms.
const request = await dusk.tranches.convert({
  market, owner, action: { kind: "requestExit", juniorAmount: 500_000n },
});
```

Exit requests escrow receipts. They continue earning junior income and taking
losses during notice and the exercise window. After notice, `convertExit` burns
the escrowed jrLP and mints srLP at its current value. It does not withdraw cash.
The standard notice is ten protocol days for every request, followed by a two-day
exercise window. Read the returned `exit` account for its `readyAt` and `expiresAt`
slots. Cancel at any time to return
the queued claim to jrLP, without refunding the request fee or ending junior
exposure. To change an exit amount or restart an expired request, cancel first
and request a nonzero `juniorAmount` with a fresh full notice and request fee.
An existing request cannot be increased or renewed in place. Cancellation and
the new request can be instructions in one atomic transaction. Conversion can
also be blocked by an unsettled insolvent
liquidation. On oracle-priced markets, the `convertExit` builder includes the
configured feeds and compute budget so the program can check funded hLP vaults
at the current slot. Entering junior, requesting an exit and cancelling a
ticket work during a feed outage. A failed transaction does not silently
extend a window.

Interest credited before an ordinary LP transfers or converts remains with that
holder: the transfer hook, deposits, withdrawals, conversions and harvest
checkpoint every party against the lane's growth index, so no catch-up
transaction exists. Interest credited to a junior generation before a wipe stays
claimable from its retired cohort's frozen index; harvest it with
`retiredJuniorMint`. Wiped receipts have no principal but may still own
earnings. `burnRetired` removes those receipts without giving them
new-generation capital. When a replacement redeems residual reserve shares,
the outgoing cohort receives the proceeds through its final income indexes.
On oracle-priced markets the replacement transaction includes the configured
feeds and compute budget. A fully wiped cohort can retire during a feed outage.

The permanent junior seed receives income even without external jrLP holders.
`fundSeed` moves its credited interest, as reserve cash allows, into seed-owned
custody. `compoundSeed`
reinvests balanced asset amounts without issuing senior tokens; unmatched assets
remain seed-owned custody until a matching amount is available. These custody
balances do not count as productive junior coverage until reinvested.

Rate defaults are exported as `RISK_RATE_DEFAULTS`; the market configuration and
creation helpers can override initial terms; the operator can tune future dynamics after notice. `riskCoverageSignalNad` uses one junior
capital budget across both debt assets. Pass the side's `totalDebt`, `cashReserve`,
and `hlpFundingDebt` from the market preview as its final three arguments.
Only omit the funding argument when the side has zero hLP funding. Public loans
and isolated leverage determine `utilizationBps`. An hLP-only side has zero
public utilization and participates in the shared junior-coverage signal.

The operator can appoint a parameter manager using a timed announcement with
`nextManager`. Managers cannot change ownership, manager appointments, revenue
recipients or the operator interest share, and cannot replace an operator's
pending announcement. `dusk.operator.removeManager({market, operator})` revokes
the manager immediately and invalidates its pending bundle. Operator-authored
bundles are preserved. Every ownership transfer clears the manager; it cannot
be retained or replaced in the handoff bundle. The successor appoints a manager
through a separate full-notice announcement.
