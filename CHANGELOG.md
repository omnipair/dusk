# Changelog

Program releases of Dusk and the leverage delegate on Solana mainnet. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
version is the programs' crate version. The SDK (`@omnipair/dusk-sdk`) has its
own version, given with each release. Full notes for each release are in
`docs/releases/`.

## [2.1.0] - Unreleased

Mainnet upgrade of Dusk and the leverage delegate from 2.0.0. SDK 4.1.0.
Full notes: [docs/releases/2.1.0.md](docs/releases/2.1.0.md).

### Added

- Fee orders in the leverage delegate (`create_fee_order`, `update_fee_order`,
  `execute_fee_order`, `cancel_fee_order`): a keeper claims an LP's srLP fees and
  reinvests them or converts them to one token, by the owner's rule.
- `close_orphaned_leverage_order` in the leverage delegate: anyone may close an
  exit order whose position is gone; the rent returns to its owner.
- `extend_market`: appends the daily hLP funding limit and the oracle ceiling's
  loss record to a market created before them (5,248 to 5,378 bytes). Anyone may
  call it, once per market.
- A daily limit on the funding hLP deposits add: 30% of the borrowed asset's
  borrow depth per day, counted at the symmetric EMA price
  (`DailyHlpFundingLimit` operator update, `HlpDailyLimitExceeded`).
- On oracle-guided markets the depth refill gives the recognized-depth ceiling
  back what losses took from it, and no more (`Market::oracle_ceiling_loss`).
- [Price integrity specification](docs/PRICE_INTEGRITY.md): the permitted effect
  of every instruction on price and depth, with whole-transition tests.
- SDK 4.1.0: compute budgets for every trade builder, fee-order and versioned
  protection-order builders, transaction size checks.

### Changed

- Every swap fee is paid in the token the trade pays in; the LPs' share is a
  claimable fee and never reserve principal.
- hLP vaults settle exactly: each rebuild fixes the debt first and conserves the
  vault's equity at the trade's end price; the trade that causes the rounding
  pays it; entries are priced on the vault's exact value.
- Every swap settles the vaults' hLP funding; an exit given both vaults' srLP
  accounts settles it first. hLP orders and hLP protection exits require those
  accounts.
- srLP deposits wait while an hLP vault is frozen; exits never wait.
- The outflow breaker meters borrows. Borrows and payouts may fill a meter to
  75% of the daily cap (was 50%); the floors follow a higher balance with a
  one-day half-life (was 2.4 days).
- An emptied pool relaunches at its first deposit's own price.
- A leverage open or increase must name a worst fill.
- New markets name their LP tokens `<pair> Senior LP` and `<pair> Junior LP`.
- Compute: a swap on the live META/USDC market about 0.31–0.34M units (was
  541k), a 2x leverage open 0.46–0.50M (was 1.24M); every measured instruction
  under 1.4M.

### Removed

- Swap-fee compounding, the one-token fee setting (fee collected in base only
  or quote only) and the daily borrow limit. Their stored fields stay as
  reserved bytes; previews and events keep their fields at zero or `u64::MAX`.
- SDK exports `SWAP_FEE_COLLECT_*`, `MAX_DAILY_BORROW_BPS` and
  `dailyBorrowLimitParameterUpdate`.

### Fixed

- A recenter bucket release (the ramp step to CPMM, or an operator controller
  update of a CPMM market) keeps the price: the bucket becomes unpriced
  remainder instead of moving spot, and the oracle ceiling, its loss record and
  the risk depths rescale by the shape change alone.
- Every hLP exit keeps the priced point, including exits taken before the swap
  that rebuilds the vaults after an external write-off.
- srLP entries and exits beside an hLP vault keep the price while a recenter
  bucket is held (present since 2.0.0): the entrant's bucket premium stays
  unpriced remainder until the depth refill returns it. Beside vaults
  `add_liquidity` and `remove_liquidity` cost about 4k compute units more.

### Security

- Fixes recorded in [docs/AUDIT_CLOSEOUT.md](docs/AUDIT_CLOSEOUT.md) for this
  upgrade line, including VJ-01, VB-01, VB-02, VB-03, VI-01, VT-02, the hLP
  settlement-rounding findings (UH, UT, UV, VP), NM-MAIN-AMM-01, W-M1, R-F1,
  U-L1, CF-01, F5, F8 and the wide-math compute report. See the release notes
  for each.

## [2.0.0] - 2026-12-23

First mainnet deployment of Dusk and the leverage delegate, from `4956e99c`.
SDK 4.0.0.
