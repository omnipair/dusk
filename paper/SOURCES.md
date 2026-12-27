# Implementation sources for the whitepapers

> **2026-12-27 release 2.1.0 update:** the table below maps the October 23
> snapshot. Release 2.1.0 anchors are in the second table, and the expanded
> paper's Appendix I repeats them. Rows for fee compounding, input/output fee
> collection, spot-swap cash carry and the public daily bucket describe
> mechanisms that release 2.1.0 removes.

> **2026-11-08 borrow-controller update:** the controller rows below map the
> October 23 snapshot, not the active program. See
> [the current controller specification](../docs/BORROW_RATE_CONTROLLER.md) for
> current source anchors and semantics.

> **2026-11-05 policy update:** standalone insurance was removed. Current losses flow through junior then senior; junior exit requests cost 50 bps and liquidations cost 300 bps. The retained papers, numerical results, and scripts below describe their pinned historical engines, not the current waterfall. See [current policy](../docs/CREDIT_LOSS_WATERFALL.md).

Reviewed source: integration candidate of PR #45 at `04941f19` and PR #52 at `2f46e0e7`, October 23, 2026. This is a code snapshot, not a deployment claim. Paths below are relative to the repository root. The separate numerical replay is pinned to earlier #45 source `5c0aca7fcb582418f1c5b99061d4ff7605b6f185`.

| Paper claim | Implementation source and semantic anchor |
| --- | --- |
| Stored live = cash + indexed public and isolated debt + hLP live | `programs/dusk/src/transitions/ledger.rs`: `assert_virtual_reserve_invariant`; `programs/dusk/src/state/market.rs`: `Debt` |
| Unpaid public and isolated interest excluded from executable curve | `programs/dusk/src/transitions/amm/mod.rs`: `unrealized_interest`, `curve_reserve`, `integrated_curve_state_nad` |
| Reserve custody claims, donations excluded | `programs/dusk/src/instructions/accounts.rs`: `require_reserve_custody` |
| Nested tail/core/shoulder geometry, exact CPMM configuration | `programs/dusk/src/transitions/amm/curve.rs`: `ConcentratedCurveParameters`, `ConcentratedCurveCache::geometry`, `prepare_concentrated_cache_at_point` |
| Deferred controller and protected recenter funding | `programs/dusk/src/transitions/amm/mod.rs`: `credit_protected_recenter_reserve`, deferred controller and retention logic; `programs/dusk/src/instructions/prepare_swap.rs` |
| Active gross-path divergence, bounded fee basis, input/output collection | `programs/dusk/src/transitions/amm/mod.rs`; `programs/dusk/src/transitions/amm/fees.rs`: `gross_path_divergence_fee_raw`, `hard_total_fee_budget_floor` |
| Fee compounding and frozen srLP eligibility | `programs/dusk/src/transitions/liquidity/hlp/integrated.rs`: `apply_compounded_srlp_fee`; `programs/dusk/src/transitions/ledger.rs`; `programs/dusk/src/state/market.rs`: `FeeProfile` |
| Algebraic ordinary-tranche quote and endpoint ownership | `programs/dusk/src/transitions/liquidity/hlp/integrated.rs`: `IntegratedCurveState`, `reconstruct_hlp_endpoint`, `reconstruct_hlp_ownership` |
| Depth without spot motion: fixed-shape ordinary scaling and distinct radial hLP ownership | `programs/dusk/src/transitions/amm/curve.rs`: `prepare_concentrated_cache_at_point` and homothetic branch selection; `programs/dusk/src/transitions/liquidity/hlp/integrated.rs`: `quote_integrated_exact_in`, `reconstruct_hlp_endpoint`; existing concentrated-liquidity scaling test in `programs/dusk/src/tests/transitions/amm.rs` |
| Deposit funding headroom, cash floors, endpoint tolerance | `programs/dusk/src/transitions/liquidity/hlp/engine.rs`: `require_hlp_borrow_headroom`, `ConcentratedHlpTransition::consume`, `interest_cash_floors`; `programs/dusk/src/instructions/prepare_swap.rs` |
| hLP funding recovery, activation, discount, critical ratio, bonus | `programs/dusk/src/transitions/liquidity/hlp/recovery.rs`: `quote_hlp_recovery`; `programs/dusk/src/transitions/liquidity/hlp/engine.rs` |
| Full-value hLP terminal waterfall, EMA/depth native recovery, principal-only insurance, caller bounds, surviving funded yield | `programs/dusk/src/transitions/liquidity/hlp/engine.rs`; `programs/dusk/src/transitions/amm/liquidation.rs`; `programs/dusk/src/transitions/liquidity/hlp/flash_terminal.rs`; `programs/dusk/src/instructions/spot/close_insolvent_hlp.rs` |
| Cash-funded interest, hLP harvest and carry on constrained swaps | `programs/dusk/src/transitions/liquidity/hlp/harvest.rs`; `programs/dusk/src/transitions/amm/swap.rs`; `programs/dusk/src/instructions/liquidity/fund_interest.rs` |
| Atomic hLP flash recovery | `programs/dusk/src/instructions/hlp_flash.rs`; `programs/dusk/src/transitions/liquidity/hlp/flash.rs`; `packages/dusk-sdk/src/hlp-liquidation-client.ts` |
| Public admission, stored factor, shadow risk curve, daily bucket | `programs/dusk/src/transitions/lending/mod.rs`; `programs/dusk/src/math/risk.rs`; `programs/dusk/src/state/market.rs`; lending borrow/withdraw handlers |
| Historical index accrual before anchor update; all debt domains in utilization | October 23 snapshot of `programs/dusk/src/transitions/lending/mod.rs` and `programs/dusk/src/math/risk.rs`; these anchors no longer exist on current main |
| Historical defaults and bounds | October 23 snapshot of `programs/dusk/src/constants.rs` and `programs/dusk/src/state/market.rs`; see the update notice above |
| Flash liquidation, affordable discount, fees and emergency gating | `programs/dusk/src/instructions/flash_liquidation.rs`, `emergency_liquidation.rs`; `programs/dusk/src/transitions/liquidation_policy.rs` |
| EMA-priced internal execution and smoothed depth | `programs/dusk/src/transitions/amm/liquidation.rs`; `docs/calibration/EMA_SETTLEMENT_CLOSEOUT.md` |
| Isolated margin, entry limits, cash settlement and closeout health | `programs/dusk/src/transitions/leverage.rs`; `programs/dusk/src/instructions/leverage/` |
| Conditional entries, margin exits, hLP stops, escrow yield/bounty | `programs/leverage_delegate/src/lib.rs` and its modules |
| Harvest owner/recipient/authority, canonical destination | `programs/dusk/src/state/yield_account.rs`; `programs/dusk/src/instructions/liquidity/harvest.rs`, `set_yield_recipient.rs`, `set_harvest_authority.rs` |
| Reusable governance balance and revocable delegation | `programs/dusk/src/state/governance_balance.rs`; `programs/dusk/src/instructions/governance/balance.rs`, `delegated.rs` |
| Atomic LP metadata creation | `programs/dusk/src/instructions/market/initialization.rs` |
| Stored margin terms, aggregate entry charge and position actions | `programs/dusk/src/transitions/leverage_margins.rs`; `programs/dusk/src/state/leverage_position.rs`; `docs/STORED_LEVERAGE_MARGINS.md`, `docs/LEVERAGE_POSITION_ACTIONS.md` |
| Seven governance families | `programs/dusk/src/state/parameter_proposal.rs`: `ParameterFamily`, `MarketParameterUpdate` |

## Release 2.1.0 anchors

| Paper claim (Section 8) | Implementation source and semantic anchor |
| --- | --- |
| Fees paid in the input asset; removed settings kept as reserved bytes | `programs/dusk/src/state/market.rs`: `FeeProfile`, `AmmConfig`, `MarketConfig`; `programs/dusk/src/instructions/market/initialization.rs` (reserved bytes must be zero) |
| Exact hLP settlement: debt first, equity conserved | `programs/dusk/src/transitions/liquidity/hlp/engine.rs`: `settle_hlp_equity`, `hlp_debt_within` |
| Settlement rounding paid by the trade that causes it | `programs/dusk/src/transitions/liquidity/hlp/rounding.rs`: `SettlementRounding` |
| hLP entries at exact NAV | `programs/dusk/src/transitions/liquidity/hlp/engine.rs`: `hlp_exact_nav` |
| Funding settled on every swap and before a prefixed exit | `programs/dusk/src/transitions/liquidity/hlp/engine.rs`: `settle_hlp_funding` |
| Daily hLP funding limit | `programs/dusk/src/state/market.rs`: `HlpFundingLimit`; `engine.rs`: `hlp_funding_at_ema` |
| Kept point and unpriced remainder | `programs/dusk/src/transitions/amm/curve.rs`: `within_inventory`; `programs/dusk/src/transitions/amm/mod.rs`: `pricing_point_before_loss`; `programs/dusk/src/transitions/liquidity/mod.rs`: `scale_hlp_pricing_point` |
| Depth refill | `programs/dusk/src/transitions/amm/mod.rs`: `refill_depth_from_fee`, `refill_depth_after_trade` |
| Oracle ceiling loss record | `programs/dusk/src/state/market.rs`: `oracle_ceiling_loss`; `programs/dusk/src/transitions/oracle.rs`: `checkpoint_oracle_risk_depth` |
| Outflow circuit breaker | `programs/dusk/src/transitions/outflow.rs`; `programs/dusk/src/state/market.rs`: `OutflowState`; `docs/OUTFLOW_BREAKER.md` |
| Market extension | `programs/dusk/src/instructions/market/extend.rs` |
| Fee orders | `programs/leverage_delegate/src/state/fee_order.rs`; `programs/leverage_delegate/src/instructions/fee/`; `docs/fee-orders.md` |
| Price integrity | `docs/PRICE_INTEGRITY.md`; `programs/dusk/src/tests/transitions/price_integrity.rs` |
| Formal verification | `docs/FORMAL_VERIFICATION.md` |

## Derivations and numerical evidence

[HLP_DERIVATION.md](HLP_DERIVATION.md) is the GitHub-readable walkthrough. The same derivation appears in `main.tex`, under **From Yield Basis's square-root intuition to Dusk's hedge**. The expanded appendix contains the complete native trade and reconstruction trace.

The chain is `xy=k` → `W=2√(kp)` → static versus continuously maintained 2× leverage → `dW=x dp` → inventory weight → target gross leverage `1/w`. The continuously rebalanced benchmark assumes a smooth price path, self-financing adjustments and no costs. Fixed debt does not deliver the same payoff. The concentration formula describes a local hedge; it does not promise fee-free finite-move tracking.

`simulations/generate.py` produces mathematical illustrations. `simulations/native-hlp-flow.json` separately retains eight runs of the native benchmark API at the pinned earlier #45 source. The runner is `simulations/native_hlp_flow.rs`; reproduction instructions are in `simulations/README.md`. These runs include 1×/4× concentration, both hLPs, no-fee controls and 0.3% fees with/without compounding. They do not exercise current hLP fee marking, token CPIs, elapsed funding, transfer fees or external prices. The final marginal pool price is the valuation mark, not an independently observed market price.

## Integrated #52 and remaining review

PR #52 now implements full-value hLP entry and reconstruction, actual concentrated marginal-price fee marking, cash-funded interest advances, funding-first hLP harvest, spot-swap cash carry, and atomic external hLP flash recovery. The redundant `rescue_hlp` instruction is removed; native recovery remains in `swap`. Tests cover both vaults, concentration, repayment, writeoffs, fee-bearing tokens, rollback and compute limits. These implementation tests do not replace the final combined-branch audit or route-specific simulation.

The selected accounting policy keeps unpaid claims in share value, excludes them from swap pricing, and leaves no detached unpaid claim after exit. Cash-funded interest uses frozen allocation and advance/revenue accounting to prevent a second payout. The selected hLP recovery target is the opposite-token hedge, which is 2× only at balanced value weights.

## External references

Primary sources include Omnipair's GAMM documentation, Curve's StableSwap/CryptoSwap papers, Morpho's adaptive rate model and Egorov/Yield Basis leveraged liquidity. The Yield Basis paper and official compounding/leverage documentation were checked on October 19, 2026. They explain the theoretical lineage; Dusk runtime statements are grounded in the pinned code. Yield Basis already uses concentrated Curve pools, so this paper does not claim that concentrated leveraged liquidity is new or that its constant-product idealization applies to every curve unchanged.

## Verification

`source-manifest.json` hashes the mapped source files at the reviewed commit. `verification.json` records illustration checks, PDF compilation, page counts, hashes and visual review. `precommit-verification.json` records the checks run for the latest paper update; the program's own test and audit evidence is in `docs/AUDIT_CLOSEOUT.md` and `docs/FORMAL_VERIFICATION.md`. None of these documents authorizes deployment or declares the final audit complete.
