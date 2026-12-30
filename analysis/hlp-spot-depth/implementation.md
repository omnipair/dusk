# Restoring hLP spot liquidity

[Implementation results, replay data and limitations](execution-results.md)

The acceptance benchmark is holding the original quantity of each deposited asset. Mark a mixed withdrawal in that asset at exit. Separate principal tracking error from swap income, lending yield, indexed funding and realized hedge costs. Measure this before crediting the fee income so that a lucky fee period cannot hide a broken hedge.

## Acceptance criteria

- Each hLP deposit supplies live spot liquidity using the opposite asset borrowed inside Dusk. All available ordinary liquidity continues to quote. The next executable spot after settlement must reflect the extra depth. Report trader execution after all charges as well.
- Hedge impermanent loss relative to holding the deposited asset at its current price. A 100 META deposit tracks the current value of 100 META, even if its dollar price changes. Credit earned fees and lending income and deduct indexed funding. Target preservation of that principal in ordinary conditions. Material recurring shortfalls are a failed result to report, even if accounting balances. No fixed loss tolerance was agreed.
- Volatile jumps, repeated reversals, unavailable arbitrage and liquidation can produce tracking losses. Each vault owns its residuals. Never fill a shortfall from ordinary holders, the opposite vault or remaining depositors. No new principal guarantee or change to existing terminal loss rules.
- Both ordinary and leveraged deposits become live immediately. The incremental maturity fee follows the agreed 1,500-slot linear decay. Time passing alone cannot shift spot. Price new inventory risk separately for the order that creates it and allocate the full inventory charge to the exposed vaults. Preserve existing fee and custody safeguards.
- Clear residuals through opposing orders and a paid, inventory-sensitive paired flash route. No forced inventory sale through the ordinary curve. Existing rescue, funding, liquidation and withdrawal paths must be reviewed for overlap.
- In-kind withdrawals can return both assets after settling proportional debt. A holder with a shortfall must fund it atomically or the withdrawal cannot proceed. An optional external swap in the app is separate from protocol delivery.
- Retire the hLP daily deposit quota. Preserve unrelated funding cash, collateral and custody checks. No account-breaking migration, release or deployment. A tested local branch with explicit limitations is accepted for review. No production readiness claim without compute and invariant evidence.

## Distinguishing market risk from design losses

Separate external price changes, jumps between executable hedges and the cost of real fills from arithmetic, balance transfers, fee leakage and an incorrect leverage target. An internal mark moving during a customer trade does not establish an external market loss. Where there is no independent price series, label the cause as unresolved and show the modeled exposure separately. Check constant-price accounting, both directions and round trips against a frictionless holding benchmark. A systematic value leak from the design fails acceptance. An outside buyer can reduce the time inventory is open and may cost more than waiting for customer flow.

## Reuse boundary

Keep the native piecewise curve, ownership-based hedge target, indexed debt, cash and custody validation, cohort and income accounting, freeze rules and terminal waterfall. Extend the normal swap and withdrawal paths and the paid flash path. The solvent wind-down already accounts for two-token surplus on retirement. An active holder's partial withdrawal must preserve the cohort and settle only the exiting fraction. Use the earlier maturity experiment's curve inversion with linear aging. Keep the experimental paired replay as a separate reference for the production checks.

## Implementation and verification

1. Build on the audit fixes for Dusk 2.1.0. Preserve existing market layout, fee custody, interest checkpoints, ordinary LP claims and debt limits tied to available cash. Remove the time-based hLP deposit quota in both execution and preview.
2. Keep real liquidity live. Charge a temporary, input-side fee for newly added ordinary and leveraged liquidity, using pending shares and elapsed slots. Time alone cannot move the execution mark.
3. Route actual trader flow to the two leveraged vaults alongside the full ordinary book. Track each vault's signed inventory and protect its principal with a transaction-specific charge. Measure the next same-direction trade to distinguish depth from a fee rebate.
4. Hedge impermanent loss against the actual curve. For each vault, compute its LP exposure to the deposited token as the marked share of that token in the LP position. Target gross leverage equal to the reciprocal of that share. At par on a constant-product pool this gives 2×. In concentrated bands the target changes with inventory. Check both directions through the core, edges and tails, a reversal, and unbalanced vaults. Measure losses on large jumps separately from ordinary moves and repeated oscillations.
5. Match opposing orders first. Let an external buyer clear paired residuals with a declining marginal incentive and verified payment. No implicit sale of residuals into the ordinary pool or transfers from other holders.
6. Return proportional surplus in kind. Settle an exiting holder's debt shortfall in the same transaction. Verify partial and final exits, both exit orders and an outstanding hedge. Keep client quotes and account lists aligned.
7. Run focused accounting, execution, replay and compute checks. Record what was measured and which risks remain. Leave the local branch reviewable without deploying.

## Prior changes to preserve

Reviewed the first-parent merge history through aec79de4 and the pending e888dc35 fixes. These are regression requirements for this branch. They are not a claim that every prior finding has been retested.

- The 2.1.0 upgrade settles accrued funding before changing ownership. Keep the current order of slot decisions, interest settlement and curve refits. Ordinary liquidity changes and hLP exits preserve the mark. Separate a customer fill from a funding residual so the existing settlement cannot clear it for free.
- The hLP rounding and debt-step changes bound error in the coarser mint's atoms. Use checked integer arithmetic, round payments up and payouts down, and settle final remainders with the last holder.
- The consolidated audit fixes keep frozen rescues on their validated EMA reference and terminal settlements on live claims. Keep their eligibility, flash session, custody and outflow checks separate from voluntary inventory purchases.
- The interest refactor and preceding accounting fixes include transfer fees in funding cash floors. Token extension compatibility requires checking received amounts, including each leg of a mixed payout. Keep live LP supply reconciliation and preview cash limits from the pending fixes.
- Preserve the low-price SDK preview path and deterministic compute scenarios. Measure the deployment artifact with SBPF v3. The legacy retirement change does not authorize a new market layout.
