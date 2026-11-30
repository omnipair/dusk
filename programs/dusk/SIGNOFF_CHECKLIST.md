# Omnipair V2 (Dusk) Owner Signoff Checklist

Use this checklist with `RELEASE_CHECKLIST.md` before declaring the standalone
Dusk market program for Omnipair V2 production-ready. The local program gates can be completed by
engineering; the signoffs below require the relevant owners to review the final
branch, deployed artifacts, or target-cluster behavior.

## Signoff Register

| Area | Owner | Status | Evidence |
| --- | --- | --- | --- |
| Security review | TBD | Pending | Fresh review report or approval link. |
| App/front-end routing | TBD | Pending | App PR, staging URL, or routing test notes. |
| SDK/package interface | TBD | Pending | Package diff, typed usage test, or release approval. |
| Indexing/events | TBD | Pending | Indexer config PR or decoded event sample. |
| Analytics/reporting | TBD | Pending | Metric mapping or dashboard validation notes. |
| Aggregator/router integration | TBD | Pending | Quote/swap adapter notes or integration test. |
| Deployment/Squads | TBD | Pending | Buffer, proposal, approval, and execution links. |
| Post-deploy smoke tests | TBD | Pending | Target-cluster smoke test transaction signatures. |

Allowed status values: `Pending`, `Approved`, `Blocked`, `N/A`.

## Security Review

- Confirm the reviewed source is the final standalone `programs/dusk`
  tree.
- Review `programs/dusk/AUDIT_STATUS.md` and reconcile every new finding there;
  dated reports under the ignored `.audit/` directory are historical evidence.
- Review the core invariants listed in `programs/dusk/README.md`.
- Review `programs/dusk/CONCENTRATION.md`, including Dusk Concentrated AMM bounds, funded
  recentering, protected-surcharge accounting, and the no-oracle limitations.
- Review the cached-spot EMA flow and pre-action risk snapshots for swap and
  liquidity-add paths.
- Review pessimistic curve depth, tail-only CPMM borrowing, and concentrated auction-floor risk
  shapes, and each debt side's shared 24-hour leaky/token bucket. Confirm
  checkpoint-frequency-independent refill at a fixed absolute limit, the
  conservative-depth resizing rule, no repayment/exit refund, and enforcement
  only for public lending `borrow`. Isolated leverage and direct or automatic
  hLP funding do not consume the bucket because they do not lend cash out; do
  not review it as an exact trailing-window sum.
- Verify the joint CPMM/concentrated hLP predictor and correction use the
  exact trader curve/fee endpoint and leave no recognized opposite-asset
  exposure. No tracking-loss budget is enforced (the receipt budget is zero);
  confirm the uncapped curve tracking loss is accepted. Confirm both hLPs are excluded from funding
  yield and the payer's burn legs, including exact target-side shortfall
  conversion, bear the cost without an additional shared-live debit.
- Re-check passive interest-driven hLP insolvency and terminal loss recovery:
  `close_insolvent_hlp` must honor caller-supplied socialized-loss
  bounds and pay only the bounded caller bounty from recovered funding interest.
- Review reserve conservation across executable cash and swap-fee custody,
  and confirm both source-scoped hLP backing inventories stay zero (no
  transition credits them). Confirm projected aggregate
  indexed hLP debt is capped in debt-share space for every positive funding
  transition without blocking withdrawal or deleveraging.
- Review floating srLP liquidity, matched srLP redemption, and Token-2022
  transfer checkpointing.
- Review fee liabilities and settlement paths for srLP, hLP, protocol, and
  unallocated buckets. Verify reserve-custodied swap-fee
  liabilities separately from the interest ledger (credited interest,
  protocol unpaid and pending shares).
- Review every dynamic-fee component budget, the 50% aggregate hard cap,
  Huber-capped divergence potential, split-path resistance, and exact
  odd/even raw-token rounding.
- Review direct-srLP parameter governance: 1% sponsorship, strict `>50%`
  support, hLP-vault exclusion, virtual-yield accounting, seven-day timelock
  and execution window, family revisions, terminal remint, and the 80%
  utilization execution guard.
- Review fixed debt, bounded global-health contributions, stored liquidation
  CFs, normalized valuation, and liquidation/junior-first loss accounting.
- Review Token-2022 constraints and measured inventory-credit settlement.
- Review concentrated-path SBF compute reports and minimum useful token
  precision/depth tests.
- Confirm soft borrow and soft liquidation remain disabled unless a separate
  reviewed spec has been merged.
- Confirm LLAMMA-style liquidation, Jupiter/external aggregator conversion
  routing, explicit hedge premium pricing, user-selectable settlement side, and
  stale locked collateral-factor machinery remain out of scope unless separate
  reviewed specs have been merged.

## App / Front-End

- Route new Dusk market creation, liquidity, swap, lending, liquidation,
  tranche, yield, protocol-fee, and hedge flows to `DUSK_PROGRAM_ID`.
- Do not sort Dusk market mints client-side; creator-chosen base/quote order
  defines the market and displayed price direction.
- Display srLP as floating reserve-side yield LP shares.
- Display hLP as aggregate hedged LP vault shares with underlying borrowed
  debt, not as wrapped srLP.
- Surface reduce-only behavior and emergency reduce-only expectations.
- Surface proposal metadata/digests, direct-srLP support at risk, the frozen
  queued period, execution deadline, and terminal unlock state.

## SDK / Package Interface

- Use `IDL`, `Dusk`, and `PROGRAM_ID` or `DUSK_PROGRAM_ID` for Dusk flows.
- Use Dusk PDA helpers from `packages/dusk-sdk/src/constants.ts`.
- Confirm Dusk IDL and generated TypeScript copies match `target/idl` and
  `target/types` artifacts from the release build.
- Confirm consumer examples use Dusk `Market` accounts.
- Confirm proposal/support PDA helpers and all five proposal-lifecycle builders
  round-trip the generated IDL types. Confirm typed update helpers cover all
  seven parameter families; the handwritten SDK currently lacks the Insurance
  draw-cap variant and must be completed before approval.

## Indexing And Analytics

- Subscribe to the standalone Dusk program ID and Dusk IDL events.
- Use `MarketEventMetadata.market` as the Dusk market key.
- Track srLP supply, hLP vault-owned srLP, hLP supply, hLP debt, global-health
  contributions, stored liquidation CFs, junior/senior loss allocation, fee liabilities, and
  market health as separate Dusk metrics.
- Decode `LiquidityAdded`, `LiquidityRemoved`, `SwapExecuted`,
  `MarketDebtUpdated`, `BorrowPositionLiquidated`, yield, protocol-fee, hedge, and
  tranche events from the Dusk IDL.
- Confirm analytics labels use Dusk market terminology.

## Aggregators And Routers

- Treat Dusk `swap` as its own venue/source.
- Always pass `min_asset_out`; consume the official preview because a Dusk
  market may be exact CPMM or Dusk Concentrated AMM and may charge dynamic surcharge.
- Surface base, divergence, volatility, retained, and distributed fee
  components separately.
- Do not assume Dusk srLP behaves like a fixed-principal protected LP token.
- Respect reduce-only mode and risk/circuit-breaker failures.
- Confirm Token-2022 transfer-fee assets are quoted against measured inventory
  behavior where relevant.

## Deployment And Verification

- Dusk is pre-deployment. Confirm the reviewed artifact creates fresh layout-v1
  markets; migration/import behavior is outside this release.
- Confirm `programs/dusk/src/lib.rs` declares the intended program ID.
- Build the verifiable binary with production features and embedded
  `GIT_REV`/`GIT_RELEASE` metadata.
- Deploy the upgrade buffer through the documented Dusk buffer workflow.
- Transfer upgrade buffer authority to the configured Squads vault.
- Create, approve, and execute the Squads upgrade proposal.
- Verify the deployed binary with `solana-verify` using trailing cargo args for
  `--features production` and the release metadata config.
- Submit the verified build to the OtterSec registry.

## Post-Deploy Smoke

Record target-cluster transaction signatures for:

- market initialization;
- add liquidity and remove liquidity;
- claim srLP and hLP yield;
- swap with slippage protection;
- deposit collateral, borrow, repay, and withdraw idle collateral;
- healthy liquidation rejection;
- unhealthy liquidation on a controlled test market;
- junior exhaustion and remaining senior-loss liquidation paths;
- deposit single-sided liquidity and withdraw single-sided liquidity;
- reduce-only mode rejection for risk-increasing paths.
- create, support, queue, execute, and withdraw a direct-srLP parameter proposal.
