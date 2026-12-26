# Verified implementation review

This is author verification of the bounded OP-GAMM changes, not an independent security audit. No open vulnerability severity is assigned from an unverified hypothesis.

## Confirmed and corrected

- **Frozen hLP ownership reconstruction:** double-counted frozen inventory and inconsistent static-supply reconstruction could create repeatable native-cycle gains. Fixed in `transitions/amm/mod.rs` and `transitions/liquidity/hlp/engine.rs`; regression spans both directions, decimal scales, shapes and frozen masks.
- **Carried interest reconstruction:** endpoint net NAV and backing require distinct treatment. Added explicit carry cover and certification of the exact rounded endpoint; repeated carry/materialization and fee/frozen cycle tests pass.
- **OP credit admission:** movement across native invariant scales must not create new recognized credit depth. `checkpoint_oracle_risk_depth` enforces the ceiling, exercised by both-direction and split exit-loan tests.
- **Transaction feasibility:** duplicate quote computation and unreclaimed temporary allocations caused concrete SBF failures. The authenticated callback context, value-only output path, exact integer optimizations and SPL-equivalent allocation changes resolve the exercised full/partial and Token-2022 routes without increasing test budgets.
- **Oracle recovery in distress:** ordinary proposal admission blocked replacing or disabling a stale source after an adverse price move. Exactly one oracle-policy update now bypasses utilization and market-health admission in both execution layers. Authentication and governance checks remain mandatory, and mixed proposals retain ordinary admission. Regressions cover both debt directions, replacement/disable, rollback, liquidatability and the utilization boundary. Following main's PR #59, liquidation health uses the read-only `previewLiquidationHealth` interface; its source binding rejects stale reports and the position is unchanged by preview.

## Boundaries verified

Every default native market can activate an oracle through governance; no immutable creation-time oracle bounds exist. Creation accepts an optional policy atomically; invalid policy rolls back creation and the treasury charge. A positive initial weight requires an authenticated report before first liquidity. Mathematical policy limits and governance for all subsequent policy changes remain enforced. Source binding is per invocation; deserialization drops authority. Pyth requires full verification. Provider-independent layout selection accepts a true direct pair report or a ratio of both assets in a common denomination; it never substitutes a dollar peg. Layout 8 authenticates both legs separately and persists per-leg replay state. New-source governance validates the replacement while retaining claims and debt; the old dead source is not required. Stale direct debt repayment does not authorize new risk. Fixed callback account identities cannot change while an approved quote is pending; the pending context is cleared before settlement and rollback removes it on failure.

## Remaining design limitations

Wrong but authenticated reports can cause economic losses. λ/source changes can transfer value through repricing. A feed read does not rehedge an idle hLP. Fixed-point/nonlinear work limits can reject transactions. Recognized credit depth does not yet grow from a deployed retained bucket without new shares. These are disclosed in [implementation status](OP_GAMM_IMPLEMENTATION_STATUS.md); finite tests do not establish universal solvency or replace an independent audit.
