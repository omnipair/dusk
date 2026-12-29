# Bounded OP-GAMM implementation

Updated 6 November 2026 for the operator-only conversion. The bounded pricing kernel originated in merged PR #45 and #52. This is the integrated bounded design, not the paper’s unbounded blend. Historical research and validation below retain their original dates. The [market operator contract](MARKET_OPERATOR.md) defines current authority, parameter notice, revenue and numerical accounting.

## Market contract

Market creation accepts an optional oracle policy alongside the other parameters. Omission selects an empty policy and λ = 0; a supplied policy launches the market with its chosen source and weight. Creation validates the policy and emits it in `MarketCreated`; first liquidity authenticates a current report for positive weight. Provider/feed identity and the complete oracle policy are immutable after creation. Neither an operator bundle nor LP ownership can activate, replace or disable the oracle. Positive weight remains below 100%, with an adjustment multiplier above one. No provider allowlist or Horus privilege is introduced.

- **λ = 0:** native Dusk pricing, no feed-account dependency. Lending, leverage and hLP use that same native pricing path.
- **Positive λ:** 1–9,999 basis points. For native price N, external reference O and cap M, the marginal price is `N × exp(clip(λ × ln(O/N), −ln(M), ln(M)))`. Clipping preserves full-range native tails; it limits adjustment rather than guaranteeing exact oracle tracking.
- **One consumer path:** read authenticated on-chain accounts. Upstream verification/update can precede Dusk in the same transaction. Dusk does not fetch off-chain data or verify a separate raw signed-report format.
- **Independent provider/layout choices:** one directly denominated pair feed or two asset feeds in a common denomination, for both normalized providers and fully verified Pyth `PriceUpdateV2` accounts. Ratios include quote-asset uncertainty without assuming a dollar peg. Layout 8 persists per-leg replay counters/content hashes; normalized legs identify their respective mints and common denomination.
- **Invalid/stale source:** price-sensitive actions reject. Debt-token repayment and collateral additions can proceed without granting price authority. There is no automatic switch to native pricing, time-decay liquidation, or guaranteed external execution during an outage.

Pyth reports identify a feed by ID. They do not carry the market mints.
The creator selects that mapping. A verified listing must check it against
an independent catalog using `assertPythMarketBinding`, or supply `pythCatalog` to the SDK
launch builder. A direct entry binds the ordered pair and one feed ID. A ratio
entry binds both IDs in order. Neither check changes on-chain admission.

The provider, accounts, feed identities, age in seconds and slots, confidence limits, and ratio publication skew are selected by the market. Account owner, format, instrument identity, status, positivity, future timestamps and replay/equivocation are checked on-chain. A stored observation is history, not an execution capability: authentication is repeated after every account deserialization.

There is no oracle-replacement exception to parameter execution. A market with an unavailable configured source retains that data dependency; operator authority cannot bypass authentication or switch to another source. Price-free repayment remains supported.

Liquidation follows main's health-only policy from PR #59: there is no stored distress episode or incentive clock. `previewLiquidationHealth` is read-only and authenticates the same selected oracle; begin/emergency execution independently checks current health. See [health-only liquidation](HEALTH_ONLY_LIQUIDATION.md).

## Coupled execution and accounting

Swaps, lending marks, leverage closeout and hLP valuation use the bounded market price. Lending does not substitute the raw external price for the executable market price. Existing cash, daily-rate, health, stored-margin and transfer-fee constraints remain active.

Emergency AMM settlement, its recovery proof and the terminal hLP close price the configured native curve at the symmetric EMA price and the depth EMA capped at live depth, exactly as on a native market. The EMA already observes the bounded market price, so the reference does not apply the live oracle a second time. Real settlement after that reference quote still uses the bounded market.

The positive-weight output solver uses outward-rounded Q56 intervals. Native primitives and available special cases are analytic; other regions use bounded Taylor integration. The rounded ownership endpoint must have a nonnegative lower conditional-invariant bound. Baseline preparation gains stay with LPs. Uncertainty, overflow, nonconvergence or insufficient cash rejects the transaction. Neither floating point nor an approximate root alone authorizes output. A point's coordinate is an interval that holds it, or a rejection: where the reserve ratio or the center's reciprocal rounds to a few Q56 units, the coordinate takes the ratio as one exact quotient, and a band whose root the interval cannot enclose rejects rather than being skipped. The bounded mark cannot represent a price below one Q56 unit of quote per base (about 1.4e-17), so reads there reject.

hLP net NAV is separated from cash/backing and carried interest. The endpoint accounts for indexed debt, raw-atom share rounding and frozen cohorts. A bounded fixed-point iteration solves carry cover at the materialized mark; failure rejects rather than settling an inconsistent endpoint. The native frozen-hLP double-counting/denominator regression is fixed as a prerequisite.

Fresh authenticated observations update price/volatility history without silently rehedging hLP. hLP still needs an executing transaction and available cash to rebalance. Existing funded maintenance/recovery paths remain necessary in idle markets.

A recognized-depth ceiling prevents movements between native invariants under OP trades from manufacturing lending capacity: reads take `min(ceiling, live tail)`. Real ordinary LP share additions and removals scale that ceiling. Only recorded losses (a socialized loss, an emergency inventory settlement, a terminal hLP close, a relaunch) lower it to the live tail; a swap, recenter or share move keeps it, so an OP trade that dips the tail lowers recognized depth only while the dip lasts. A loss recorded while a trade has dipped the tail keeps that dip. A liquidation swap records its loss again after it rebuilds the hLP vaults; after an external or no-swap write-off, or a terminal hLP close (for the other vault), the vaults rebuild at the next swap, a neutral checkpoint, which can leave the ceiling about 0.2% above the tail (accepted). Normalized feeds carry whole-nad prices, so initial liquidity and a relaunch after a reset both require each report to be at least 1e-6 (1,000 nad). An initialized pool may continue below that threshold. **Current limitation:** a recenter that deploys the retained bucket adds reserves without new ordinary shares and does not raise the ceiling. That capital is LP-owned, but the credit ceiling can lag it. A shape change at unchanged reserves rescales the ceiling, and its loss record, with the tail. This is disclosed conservative admission, not an external depth oracle or a new interest surcharge.

## Delegated close and SDK

Dusk prepares the selected close once and exposes a temporary quote in its own position account during the read-only approval callback. Partial closes also include the full-position trigger value. The delegate checks the selected slice and payout against that authenticated context rather than rerunning the OP solver. Dusk protects market, position, mints and both source accounts across approval, checks actual token credit, and clears the context before settlement. The account cannot retain a successful transaction’s approval quote. Standalone delegate calls cannot supply it.

SDK builders resolve the selected feeds and append them after existing hLP/hook account prefixes. Positive-weight transaction builders request compute/heap budgets; raw instruction builders require the composer to add budgets before binding flash instruction indices. Operator execution resolves only the immutable configured feeds. Virtual-book snapshots include feed bytes and policy identity; samples from changing observations are not combined into one depth view. All four vendored Dusk/delegate IDL/type files are regenerated with the source interface.

## Historical validation and practical bounds (31 October 2026)

At that implementation checkpoint, the complete required local CI sequence passed. Oracle-update cases below describe the former governance ABI; they are historical evidence, not current operator capabilities:

- **577 native Dusk tests**, including fixed-observation repeated cycles, accrued carry, both frozen cohorts, compounded fees, λ = 0, both-direction and split exit loans, and governance transitions with outstanding debt/claims.
- **153 LiteSVM tests**, exercising all **77 IDL instructions** and the complete existing compute baseline. OP route cases span λ = 0, 25%, 50%, 99.99%; amplification 1, 4, 32, 2,000; both hLP vaults; changing reports and funding accrual; and full fee compounding at amplification 4. Delegated full/partial closes, Token-2022 fees, invalid-source rollback, price-free principal/interest repayment, Pyth activation, stale-provider replacement and return to native mode are included. Creation cases cover optional normalized/Pyth policy selection, invalid-policy rollback including the treasury charge, and missing/stale feed rejection before first liquidity.
- **82 SDK tests**, including wire encoding, automatic market-address resolution, creation packet limits, feed resolution, transaction budget ordering, governance and virtual-book identity.
- Independent high-precision invariant/price references, wide division/root differential tests, interval enclosure tests and a transfer-hook resolver comparison against SPL. See [numerical evidence](../analysis/op-gamm-implementation-2026-10-30/README.md).

The [machine-readable validation record](../analysis/op-gamm-implementation-2026-10-30/validation-main-merge-2026-10-31.json) includes every required command, source hashes and binary hashes. Formatting, hygiene, helper shape, Clippy, normal/production checks, the benchmark EMA invariant, delegate/faucet tests, TypeScript, both Anchor interfaces, clean-build identity, SDK checks and the complete runtime baseline pass. The native same-slot CPMM swap measures 99,432 CU against its unchanged 100,000-CU guard. The final suite executes 5,220 successful transactions, with a maximum of 1,275,921 CU. OP routes use the existing transaction limit; no failed transaction or enlarged diagnostic limit is counted as successful execution.

These are finite tests, not a security proof or an independent audit. Arbitrary trade size, concentration, fee policy, callback composition and integer precision still have transaction/work limits: clients must simulate the complete route. Accepted but wrong prices can still cause LP losses. Operator shape changes require announced guarded ramps that preserve funded value and market health while permitting scheduled shape repricing; center movement remains separately controlled. Asset-specific λ/cap/freshness calibration remains a deployment decision.

The certified price interval widens at extreme internal prices, because the ratio of the two reserves then keeps few of its 56 fractional bits. Its relative width is 7e-5 at the launch limits (10^-12 and 10^12), 7e-3 a hundred times beyond them and 7e-2 a thousand times beyond. The interval still contains the exact price, so nothing is mispriced, but the mark, its midpoint, becomes coarse and quotes that cannot certify their output are refused. A market launches inside the limits and its price has to move that far past one to reach this. Below 10^9 either way the width is under 10^-7.

## Separate work

Horus aggregation and optional depth-sensitive **borrow-interest** pricing remain separate from this PR’s OP-GAMM integration. The depth design uses fast deterioration/slow recovery; absent depth data means the ordinary base APR. This implementation does not claim to produce aggregate external liquidity or price outage liquidation execution. No deployed accounts or production-market migrations are assumed.

## Oracle-derived first liquidity (31 October follow-up)

A positive-weight market has no independent caller-selected opening price.
`initialize_market` rejects a nonzero launch-adapter bootstrap price for guided
creation. At first liquidity, `preview_add_liquidity` uses the invocation's
validated observation to choose reserve credits within both gross-spend caps
(after transfer-fee conversion). Base rounds down and quote rounds up to token
atoms; unused amounts are never transferred. `add_liquidity` recomputes the
same credits from measured transfers before minting srLP. The resulting native
reserve ratio matches the reference up to less than one quote atom, rather
than promising exact real-number equality. The existing min-srLP floor still
protects execution. Native first liquidity and later proportional deposits
retain their prior rules. No instruction payload or account layout changes.

Validation covers missing/stale observations, mismatched caller ratios, a
reference move between instruction construction and execution, unused wallet
funds, min-srLP rollback, mixed token decimals, and rounded-preview idempotence.

The first-deposit change also exercises a different inventory state in the
existing partial delegated-close fixture. Decimal rescaling now uses an exact
compile-time table for powers 10^0 through 10^38 instead of repeated runtime
exponentiation. Its behavior is checked against the prior implementation over
all 256 × 256 decimal pairs, five boundary amounts and both rounding directions
(655,360 cases). The oracle-partial delegated close measures 1,322,073 CU under
the unchanged 1,355,000-CU repository guard and 1.4M network cap. No curve,
invariant, liquidation, interest or rounding rule was changed for this saving.
The full 155-case SVM suite passes with 77/77 instruction coverage and the
complete required compute baselines.


The independent-feed-layout extension passes the full required local CI:
581 normal and production Dusk tests, 16 delegate tests, 83 SDK tests, and 156
LiteSVM tests covering 77/77 instructions with a complete CU baseline and no
pending cases. The transaction suite records 5,303 successful transactions and
1,327,398 CU maximum, below the unchanged 1,355,000-CU default guard. It seeds all
four provider/layout combinations and checks atomic rollback for missing/stale
legs. See `docs/evidence/oracle-feed-layouts-2026-10-31/validation.json`.
This layout-8 extension has not been deployed; live layout-7 receipts remain
historical evidence for that earlier deployed build.
