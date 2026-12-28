# Changelog

Program releases of Dusk and the leverage delegate on Solana mainnet. The
format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the
version is the programs' crate version. The SDK (`@omnipair/dusk-sdk`) has its
own version, given with each release. Full notes for each release are in
`docs/releases/`.

## [2.1.0] - Unreleased

Mainnet upgrade of Dusk and the leverage delegate from 2.0.0. SDK 4.2.0.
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
- A configurable hLP funding limit starting at 30% of borrow depth over
  24 protocol hours. The new `RiskLimits` proposal covers outflow settings
  and hLP funding together. A positive global ceiling survives the upgrade.
  The maximum daily refills are 30% for outflow and 50% for hLP.
- On oracle-guided markets the depth refill gives the recognized-depth ceiling
  back what losses took from it, and no more (`Market::oracle_ceiling_loss`).
- [Price integrity specification](docs/PRICE_INTEGRITY.md): the permitted effect
  of every instruction on price and depth, with whole-transition tests.
- SDK 4.2.0: compute budgets for every trade builder, fee-order and versioned
  protection-order builders, transaction size checks.

### Changed

- Every swap fee is paid in the token the trade pays in; the LPs' share is a
  claimable fee and never reserve principal.
- Swaps and in-place rebuilds check hLP hedges against both vaults' settled
  balances. The adjustment can reduce depth to fit available inventory.
  Repeat entries use conservative value bounds. Funded leftovers from
  forfeited receipts go to protocol revenue. Exits have no new fee.
- Every swap settles the vaults' hLP funding; an exit given both vaults' srLP
  accounts settles it first. hLP orders and hLP protection exits require those
  accounts.
- srLP deposits wait while an hLP vault is frozen; exits never wait.
- Beside an hLP vault that is not frozen, srLP exits are paid and entries
  charged a share of the ordinary srLP's book at the mark (what they would get
  after a dust swap) instead of a pro-rata share of the reserves; the same value
  at the mark, a different token mix after a write-off, a close, a bucket entry
  or a release (up to 12.9% per token for a 10% exit after a terminal close).
- An hLP exit exchanges its part of its vault's residual with the other srLP at
  the mark instead of selling it on the curve (oracle-guided markets: the worse
  of the bounded and native marks), and sells on the curve only where no
  ordinary book exists.
- The outflow breaker meters borrows. Borrows and payouts may fill a meter to
  75% of the burst by default (was 50%); the floors follow a higher balance with a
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
- srLP exits no longer halt swaps beside an hLP vault holding a residual (from
  2.1.0 candidates; live 2.0.0 in 8 of the 96 states tested): pro-rata exits of
  87.5% to 99.9% of ordinary srLP after a terminal close, or a write-off and a
  bucket entry, left every swap and the remaining exit refused until a large
  srLP deposit. The last ordinary exit after an external flash close beside
  both vaults no longer waits for a swap. An hLP exit is paid what a dust swap
  first would pay it (it was underpaid up to 195 bps).
- srLP moves beside hLP vaults settle a pending vault residual first: given the
  srLP mint and both vaults' srLP accounts first in the remaining accounts,
  `add_liquidity`, `remove_liquidity`, `compound_junior_seed` (then the
  Token-2022 program) and the junior archive rebuild the vaults at the mark
  before they move, and an entry beside a held bucket after itself; without
  them they are refused (`HlpRebuildAccountsRequired`) until any swap
  rebuilds. `preview_add_liquidity` given them quotes the rebuilt entry, and
  `previewMarket`'s `srlp_exchange_rate_nad` quotes the book's rate. The
  forced rebuild clears a write-off's recovery-bonus exemption and the bucket
  anchor as a swap's does. Exits beside two vaults in a thin pool no longer
  wait for a swap (LV-02).
- `close_insolvent_hlp` rebuilds the surviving vault (it then takes the hLP
  prefix), and refuses (`HlpCloseNeedsFlash`) where it would halt swaps or
  leave an interest deficit while a flash close could run on cash; otherwise it
  closes as before, so some close always runs (LV-05, present since 2.0.0).

### Security

- Fixes recorded in [docs/AUDIT_CLOSEOUT.md](docs/AUDIT_CLOSEOUT.md) for this
  upgrade line, including VJ-01, VB-01, VB-02, VB-03, VI-01, VT-02, the hLP
  settlement-rounding findings (UH, UT, UV, VP), NM-MAIN-AMM-01, W-M1, R-F1,
  U-L1, CF-01, F5, F8, NM-R1, NM-R2, LV-05 and the wide-math compute report.
  See the release notes for each.

### Known limitations

- Where the funding an hLP vault owes exceeds the ordinary srLP's holding of
  its borrowed token (ordinary srLP at the locked minimum, or after exits of
  99% with 5% of the debt owed), swaps and that vault's exits are refused until
  an srLP deposit of about the owed funding per side (accepted with the owner,
  LV-04). Anyone can make it; the holder can deposit, exit and withdraw in one
  transaction and gets the deposit back at the mark (measured exactly).
- Right after a loss event beside hLP vaults, srLP moves that do not pass the
  vaults' srLP accounts wait for any swap (owner decision, NM-R1). SDK 4.2.0
  passes them everywhere; integrations building these instructions must too.
- Front ends that set srLP exit minimums from pro-rata reserves should allow
  for the ordinary book's token mix after such events.

## [2.0.0] - 2026-12-23

First mainnet deployment of Dusk and the leverage delegate, from `4956e99c`.
SDK 4.0.0.
