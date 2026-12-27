# Omnipair Dusk whitepapers

> **2026-12-27 release 2.1.0 update:** both papers add a section on the
> mechanisms of program release 2.1.0, the next mainnet upgrade (Section 8 of
> both; the expanded paper adds Appendix I with derivations and source
> anchors). It covers fees paid in the input asset and claimed rather than
> compounded (swap-fee compounding, the one-token fee setting and the daily
> borrow limit are removed); exact hLP settlement (equity kept whole, debt fixed
> first, settlement rounding paid by the trades that cause it, entries at exact
> NAV, funding settled on every swap, a daily hLP funding limit); the rule that
> losses keep the price and never add depth, the fee-funded depth refill and the
> oracle ceiling's loss record; the per-instruction
> [price integrity specification](../docs/PRICE_INTEGRITY.md); the
> [outflow circuit breaker](../docs/OUTFLOW_BREAKER.md); keeper
> [fee orders](../docs/fee-orders.md) in the leverage delegate; and a summary of
> the [formal verification](../docs/FORMAL_VERIFICATION.md). Earlier sections
> keep their October 23 text as a historical record, with dated notes where a
> later change supersedes them. Release notes:
> [docs/releases/2.1.0.md](../docs/releases/2.1.0.md).

> **2026-11-08 borrow-controller update:** the 70%-target adaptive utilization
> controller described in the retained papers is historical. The active program
> uses junior coverage and per-asset idle liquidity as its pricing signal. See
> [the current controller specification](../docs/BORROW_RATE_CONTROLLER.md).

> **2026-11-05 policy update:** standalone insurance was removed. Current losses flow through junior then senior; junior exit requests cost 50 bps and liquidations cost 300 bps. The retained papers, numerical results, and scripts below describe their pinned historical engines, not the current waterfall. See [current policy](../docs/CREDIT_LOSS_WATERFALL.md).

**2026-11-04 terminology update:** the current sources and both rebuilt PDFs use
**srLP** for the senior receipt. The underlying research snapshot, calculations
and historical `previous/` bundle retain their original scope. See
[the rename contract](../docs/SRLP_RENAME.md).

**2026-10-30 runtime update:** the retained research PDFs describe the earlier
time-incentive design. Current liquidation uses health alone, without registration;
see [the superseding policy](../docs/HEALTH_ONLY_LIQUIDATION.md).

**Start with [the hLP derivation and worked examples](HLP_DERIVATION.md).** It explains `xy=k`, `√p`, continuously maintained 2× leverage and the inventory-dependent hedge for concentration.

These research drafts were revised on October 23, 2026 for the integration candidate combining PR #45 at `04941f19` and PR #52 at `2f46e0e7`. The hLP accounting, harvest, cash-carry and flash-recovery mechanisms are described as implemented; final combined review remains pending. This is not a production deployment or audit certification.

## Read

- [Compact paper](dusk-v2-whitepaper.pdf): shared derivations, the October 23 mechanisms as a historical record, and the release 2.1.0 mechanisms (Section 8).
- [Expanded paper](dusk-v2-whitepaper-expanded.pdf): additional proofs, complete numerical trade/rebalance trace, source mapping, the release 2.1.0 mechanisms (Section 8), and their derivations and anchors (Appendix I).
- [Source map and validation boundary](SOURCES.md): code anchors, historical replay scope and remaining review.
- [Verification](verification.json): current PDF and arithmetic checks; [local CI receipt](precommit-verification.json).
- [Historical comparison](COMPARISON.md): unchanged July drafts and prior revisions.

Both papers explain flash liquidation, affordable partial-fill discounts, EMA-priced emergency execution with smoothed depth, stored margins/crowding, position actions, insurance, reusable governance delegation, and integrated hLP accounting/recovery. The retained native numerical replay predates the integrated hLP fee-marking change and is labeled as historical; current program behavior is covered separately by native and instruction tests.

## Build

Use Python 3 with ReportLab and Tectonic:

```sh
python3 paper/simulations/generate.py
python3 paper/simulations/verify_native.py
cd paper
tectonic --keep-logs dusk-v2-whitepaper.tex
tectonic --keep-logs dusk-v2-whitepaper-expanded.tex
```

`main.tex`, `appendices.tex`, `preamble.tex` and `references.bib` are the shared sources. Both top-level TeX files must be rebuilt after editing them. Render and visually inspect every page after compilation; update the source manifest and verification receipt when the implementation changes. Stable PDF filenames are retained beside the sources.

The generator writes disclosed mathematical illustrations, not a program emulator. The [native replay](simulations/README.md) separately checks selected program transitions, including concentration and both hLP vaults. Numerical examples do not establish profitability or liquidation liveness in every market.

The 2026-12-27 update changes the paper sources, both PDFs and the verification records only; the generated illustrations and the native replay reproduce unchanged. The historical `previous/` bundle is unchanged.
