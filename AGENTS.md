# Project Context

- Dusk is under active development and has not been deployed to production.
- There are no production markets, legacy deployed accounts, or migration constraints unless the user explicitly introduces them.
- Do not disable features, add production-only launch gates, or make deployment/release-scope decisions merely to close an audit finding. Surface the unresolved design risk and ask before changing product scope.
- A Cargo feature named `production` is a prospective build profile, not evidence that a production deployment exists.

# Risk Design Principles

These are product decisions, not oversights. Read them before reporting a finding or changing a guard. Record each new decision here with the README section that documents it, and decide it with the user.

- Dusk prices risk rather than blocking users. Actions that add debt (borrow, hLP deposit, collateral withdrawal against debt) are gated on market health. LP exits (`remove_liquidity`, `withdraw_single_sided`) are gated on cash, not market health, and may leave health under `borrow_market_health_floor_bps`. The LPs who stay carry that, junior first. See `programs/dusk/README.md`, "LP exits and market health" (DUSK-006).
- New debt is underwritten on a one-way admission depth (`Risk::admission_curve_depth_nad`) that falls with curve depth at once and recovers with the longer of the depth EMA's half-life and one hour (`ADMISSION_DEPTH_MIN_RECOVERY_HALF_LIFE_MS`). Without the exit gate, any admission path that reads depth a caller can restore within the same transaction can be borrowed against and emptied (audit F1); a recovery as fast as the one-minute depth EMA lets the same depth buy most of it back within minutes (re-audit M-1). Keep every admission reader on `Risk::pessimistic_depth_nad`. A curve shape change at unchanged reserves rescales the recorded risk depths, the admission depth included, since no money arrived (Nemesis LEV-02). See `programs/dusk/README.md`, "LP exits and market health".
- Leverage risk checks (open, increase, and what a decrease or partial close leaves) value closeout on the live curve scaled down to the admitted depth, and the leverage reference depth counts only the cash the admitted depth stands behind. Liquidity added within the admission depth's recovery window does not underwrite leverage. Receipts keep the live quote. See `programs/dusk/README.md`, "Isolated Leverage" (re-audit H-1).
- A borrow position's stored liquidation CF is issued by `borrow` at the current crowding, which is recorded with it, and re-issued by `withdraw_collateral` for the collateral that remains at no more than that crowding and never above the stored CF, so other borrowers' debt and LP exits cannot lower it (Nemesis R3-LEND-02). The remaining collateral is still valued at the admission depth, so an LP exit that lowers that depth can still lower, or stop, what a withdrawal may take (Nemesis R4-LEND-02). Deposits, repayments and third parties never change it; a partial liquidation keeps it and a full liquidation clears it. See `programs/dusk/README.md`, "Borrowing Limits" (DUSK-026).
- Global health counts a side's contributions at no more than their recorded debt-token value at today's symmetric EMA, recorded at the symmetric EMA too so a same-slot sale cannot depress a record (Nemesis R2-LEND-01), so collateral appreciation cannot lift a contribution capped at a lower price past its cap. Positions recorded under their cap lose any appreciation until they are next written; positions written at prices on both sides of today's can still count up to the cap on today's total debt. See `programs/dusk/README.md`, "LP exits and market health" (DUSK-027).
- Public loans and isolated leverage determine cash utilization for governance, concentration ramps and borrow rates. Junior coverage includes indexed hLP funding. The borrowed-asset cash cap applies to funding increases on new hLP deposits. See `programs/dusk/README.md`, "hLP Vaults" (DUSK-005).
- Junior exits use a fixed ten-protocol-day notice at every queue depth. See `programs/dusk/README.md`, "LP exits and market health" (DUSK-022).
- Governance can raise the protocol's swap share (up to 100%) and change the auction split at once, while junior holders are locked by the exit notice. Junior trusts governance not to cut its share without warning; there is no notice period for these changes. The protocol's interest setting is an additive borrow-rate markup (up to 2x what borrowers and hLP funding pay), not a cut to LP or junior interest; each market adopts it at its next accrual. See `programs/dusk/README.md`, "LP exits and market health" (Nemesis REV-04, R2-REV-03).
- The whole liquidation fee is protocol revenue; none of it goes to junior, so a just-in-time junior entrant gets none of it. Junior earns its share of borrow interest, which accrues continuously, and of swap fees, paid to the receipts outstanding at each swap. A liquidation sold through the Dusk AMM therefore still pays junior that sale's swap-fee share at once, bounded for an entrant by the exit notice and fee (audit FEE-01). Junior's pay for first loss does not rise with liquidation fees. See `programs/dusk/README.md`, "LP exits and market health" (DUSK-055; Nemesis REV-01, 02, 03 and 06).
- Progressive maintenance is per leverage position, not per owner. Splitting exposure across position IDs lowers each position's maintenance margin; lenders carry the thinner buffer on the combined unwind. The H-1 fix leaves it unchanged. See `programs/dusk/README.md`, "Isolated Leverage" (DUSK-117).
- hLP stop orders trigger on principal NAV at the live curve, not a price EMA. The per-swap re-hedge keeps that NAV price-neutral, so a same-slot price push moves it by under a basis point, and a frozen vault, which the re-hedge skips, cannot be exited. `a_same_slot_swap_cannot_push_the_hlp_stop_nav` and `a_frozen_hlp_vault_cannot_be_exited_by_a_stop_order` pin both. See `docs/protection-orders.md`, "hLP stop orders" (audit F2).
- An hLP cohort that swaps round down to nothing keeps its receipt mint, since only an explicit settlement rotates a cohort (DUSK-074). The next deposit restarts the vault as a first deposit when the leftover receipts are at most one ten-thousandth of it; they keep about their own count in atoms. A vault that holds no position does not block the `MIN_LIQUIDITY` reset. `a_rounded_dust_hlp_cohort_restarts_on_the_next_deposit` and `dust_hlp_receipts_do_not_block_the_last_lp_exit` pin both. See `programs/dusk/README.md`, "hLP Vaults" (audit AMM-01).
- Liquidation partials take at most half: a flash partial burns at most `LIQUIDATION_CLOSE_FACTOR_BPS` of the debt shares at the ramp discount and must improve health, judged with maintenance held at its starting rate so a tiered leverage rate's drop cannot pass a fill that raises debt per collateral (Nemesis CF-01). A flash full close needs EMA insolvency or that this half cannot improve health. There is no recovery target and no proof over fill sizes, so per-call compute stays bounded. The owner carries the over-liquidation: half fills just under maintenance, most of the position in a run of partials near the improvement line, and a rounding-opened full close on positions of a few dozen atoms. See `programs/dusk/README.md`, "Liquidation close factor" (Nemesis LEV-01; replaces DUSK-018's first-recovery proof).
- Emergency settlement is the write-off path for bad debt: it opens only when a position is insolvent at the EMA price, settles it whole and needs no outside liquidity. Junior absorbs first only what the collateral leaves unpaid at the EMA price, plus the caller reward; the rest of the write-off, the reference curve's impact, is matched by the collateral the pool takes in and is shared by every LP. Solvent positions liquidate through flash routes only. See `docs/LIQUIDATION_DECISIONS.md` (Nemesis R2-LEV-01, 2026-12-09).
- Emergency settlement and the native hLP terminal close price their reference curve at `Risk::settlement_depth_nad`: the depth EMA, never above the live depth. Depth that leaves stops counting at once; depth that arrives counts only as the EMA follows it. The settled position carries depth drops, including an LP exit just before its sale; the LPs who stay no longer pay for depth that has left. Eligibility stays linear symmetric-EMA health. See `programs/dusk/README.md`, "Emergency settlement depth" (Nemesis LEND-01; replaces the 2026-10-16 depth rule).
- Junior exit conversion is not blocked by pending borrower or leverage bad debt. A holder whose exit window is open can convert to senior before an insolvent position is written off and leave its share of that loss to the remaining junior holders. This is a design assumption, not a vulnerability; do not report it: junior capital is first-loss only until its exit notice ends, after which the converted capital is senior. The emergency write-off needs no outside liquidity and opens as soon as the position is insolvent at the EMA price, so the gap is short, and only holders whose two-day window is open can use it. See `docs/CREDIT_LOSS_WATERFALL.md` (Nemesis R2-REV-01).
- A flash full close pays the EMA value less the ramp discount (0.5% rising to 5% as equity falls). Below about 3% equity at 7% maintenance the discount exceeds the equity, so the payment falls short of a still-solvent position's debt and junior pays the gap: at 1% equity, 3.35% of the position's value; always below 5% (483 bps at 0.1% equity). This is a deliberate trade-off for fast liquidation, not a vulnerability; do not report it: the discount is what makes keepers act quickly in volatile markets, and a lower one would leave more positions to slide into insolvency. See `docs/LIQUIDATION_CLOSE_FACTOR.md` (Nemesis R2-LEV-02).
- When a guard is relaxed instead of added, document the residual risk, who carries it, and why, in the README and the PR.

# Required Pre-Commit Workflow

- Before the first Anchor command in a clean checkout, run `node scripts/prepare_build.js`. Anchor 0.31.1 otherwise rewrites devnet program IDs when `target/deploy` is missing. The package build commands include this setup.
- `yarn install` runs `scripts/patch_anchor_idl_types.js` from `postinstall`. It rewrites Anchor's `IdlTypes` declarations to decode IDL types lazily; the eager upstream decoder exceeds TypeScript's instantiation budget on the Dusk IDL and fails `yarn typecheck` and `npm run check:dusk-sdk`. Run the script once in a checkout whose dependencies predate it.
- Every commit must pass the same checks as `.github/workflows/ci.yaml`. Do not create a commit while a required check is failing.
- Treat changes to instruction accounts, arguments, return types, events, program IDs, or public Rust documentation as interface changes.
- After a Dusk or leverage-delegate interface change, run:
  1. `anchor build -p dusk`
  2. `anchor build -p leverage_delegate`
  3. `npm run prepare-idl --prefix packages/dusk-sdk`
  4. `npm run check:dusk-sdk`
- Commit all regenerated SDK interface files with the source change:
  - `packages/dusk-sdk/src/idl_v2.json`
  - `packages/dusk-sdk/src/types_v2.ts`
  - `packages/dusk-sdk/src/idl_delegate.json`
  - `packages/dusk-sdk/src/types_delegate.ts`
- After a faucet interface change, run `anchor build -p faucet`; its generated IDL is currently a build artifact and is not vendored into the SDK.
- Before committing, run the complete local CI sequence:
  1. `cargo fmt --all -- --check`
  2. `yarn check:hygiene`
  3. `yarn check:code-shape`
  4. `yarn check:clippy`
  5. `cargo test -p dusk`
  6. `cargo check -p dusk --lib --features production`
  7. `cargo test -p dusk --lib --features production`
  8. `cargo test -p leverage_delegate`
  9. `cargo test -p faucet`
  10. `yarn typecheck`
  11. `yarn build:litesvm`
      Also run `yarn check:build-identity` to verify a fresh workspace preserves program IDs.
  12. `npm run check:dusk-sdk`
  13. `DUSK_REQUIRE_COMPLETE_CU_BASELINE=1 yarn test-litesvm:no-build --forbid-pending`

# Publishing the SDK

- `.github/workflows/publish-sdk.yaml` publishes `@omnipair/dusk-sdk`; never run `npm publish` by hand. The commands are in `scripts/v2/README.md` under "Publishing the SDK".
- Deployment is not a prerequisite for merging. Deploy programs with `yarn v2:deploy-devnet` and `yarn v2:deploy-leverage-delegate-devnet`; each stops before deploying when its program keypair is not the program the IDL names, then uploads the IDL from the same build through `scripts/v2/upload_idl.sh`. A deploy made any other way, a custom deploy script included, must end with `scripts/v2/upload_idl.sh target/idl/<program>.json` for each program it deploys. A merge to `main` publishes the version in `packages/dusk-sdk/package.json` when it is not on npm yet and every `packages/dusk-sdk/src/idl_*.json` matches its program's IDL account on the version's cluster.
- A pull request that touches `packages/dusk-sdk` runs the `publish-sdk` version and build checks without requiring a deployed IDL match. Deployment matching remains required before npm publishing.
- Give every change to the package a new version: `<x.y.z>-next.<yyyymmdd>` for devnet (dist-tag `next`; `-devnet.<n>` publishes under `devnet`) and `<x.y.z>` for mainnet (`latest`). npm never takes a version twice, so a merge that keeps a published version publishes nothing.
- A merge whose IDLs do not match the cluster publishes nothing and leaves a warning on its `publish-sdk` run. Once the deployment is live, re-run that run with `gh run rerun <run-id> --repo omnipair/dusk`.
- Devnet prerelease publishing compares IDLs only, so coordinate deployment before publishing a program change that keeps its interface. Stable mainnet publishing also requires the successful exact-commit release bundle and matches both on-chain binaries, IDLs and authorities. See `scripts/release/README.md`; never substitute regular build output for the verified release bundle.
- After a merge, read the `publish-sdk` run summary and `npm view @omnipair/dusk-sdk dist-tags`. A new version can return 404 for a minute or two after its publish job succeeds.
