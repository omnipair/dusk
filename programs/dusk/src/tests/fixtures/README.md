# hLP entry regression snapshot

`hlp-entry-devnet-500291305.bin` is the public Market account returned by an unsigned `preview_market` simulation at Solana devnet slot 500291305 for `7Rjrf8i81hZihsuFdPfzTaP6SiQ3JEmQs7Hfg7YNjkNm` (META/USDC). The reviewed program source was `1fa72d35973efedd47a157775cdd0d1ef3ae90d9`, deployed at slot 499930981. The file includes Anchor's account discriminator and contains no wallet keys.

The real META vault has 10,000,000 live shares and an actionable hedge (entry blocked); the USDC vault has no shares and admits entry. Tests replay the same accrued slot, then assert native admission and exact funding boundaries. This fixture is not production configuration or a source of current market values.

## VOB swap rounding regression snapshot

`vob-market-20260929.bin` and `vob-authority-20260929.bin` are public devnet Market and FutarchyAuthority account bytes captured at slot 505496119 for market `45qXCmfQrDxTDYc1k7Xu65Qo3kYHRYUkYmiCQKLvPBhL` (META/USDC). The block timestamp was 1790677156. They contain no private keys. Tests use this fixed state and timestamp to replay the twelve bid levels that exposed the fractional-output rounding carry, plus the opposite swap direction and an unexplained reserve-drift rejection. These fixtures are regression inputs, not current market data.

The raw captures remain unchanged as provenance. Native tests load separate
fixtures derived at the current market layout, the only one the program reads;
no deployed-account conversion runs in the loaders.

Run `node scripts/derive_operator_fixtures.cjs` after an Anchor build to reproduce
them. The script decodes the pinned layout-13 inputs at
`06094229d4a5a3858bf16bb4a2119157ca67b1cb`, then encodes the current layout
using the new IDL:
- The former 80% utilization admission threshold becomes the utilization rate
  upper target; the lower target defaults to 75%.
- The captures counted internal quantities at the nine-decimal minimum. The
  current layout counts them at `MIN_AMOUNT_DECIMALS`, so the script multiplies
  every stored curve liquidity, oracle tail, depth average, retention target,
  controller target, frozen hLP offset, hLP residual exposure and hLP NAV by
  `10^(max(12, decimals) - max(9, decimals))`. Raw token atoms, shares, rates
  and per-share ratios are unchanged; prices are restated at `PRICE_SCALE`
  (below).
- The SDK batch fixture re-encodes each saved swap-preview return with the same
  schema and restates its retention and ordinary-reserve quantities the same
  way.

The current layout initializes the four independent continuous fee-auction
curves per side as unconfigured. Lane defaults and recipients are preserved in
`vob-authority-layout18.bin`; the superseded linear-auction parameters are
omitted. Tests use that derived authority, while the raw capture remains intact.

The two hLP funding pricing offsets start at zero; historical payments are
not inferred. Funding settlement in the replay records the separation.

The layout-19 Market fixtures (`*-layout19.bin`) are the layout-18 derivations
with the retired income state dropped: the income receivable books, each
side's interest vault key, public interest advance, interest vault balance and
liabilities, funding-interest remainder and revenue interest liability, and
each hLP vault's interest checkpoints and remainders. Every other byte is
copied unchanged. The accrued-interest ledger starts empty (including a zero
interest deficit and no interest held by a frozen hLP vault), so the replay's
first accrual recognizes the captured outstanding interest and credits it to
the holders of record. `derive_operator_fixtures.cjs` produces the same bytes
directly from the layout-13 inputs, together with the SDK's
`virtual-book-batch-layout19.json`; the FutarchyAuthority layout is unchanged,
so the authority fixture stays `vob-authority-layout18.bin`. The layout-18
Market fixtures remain as the inputs of that step; no test reads them.

The layout-24 fixtures initialize both forfeited hLP principal balances, both
forfeited srLP balances, the junior over-burn carry, the hLP public-interest
carries, the hLP write-off recovery exemptions, the operator manager-nonce
counter and the one-way admission depth to zero, and clear both hLP
terminal-settled flags. The original balances are preserved in the native
replays and SDK batch, and so is every price, restated at `PRICE_SCALE`; the
admission depth takes its first value at the next risk refresh.

On 2026-12-11 the layout-23 Market fixtures and the SDK batch fixture dropped
`MarketConfig.borrow_market_health_floor_bps` and
`ConcentrationRamp.collateral_fee_haircut_bps` with the market health floor
(6 bytes). Every other value is copied unchanged.

The layout-23 Market fixtures and the SDK batch fixture then gained the two
hLP vaults' `fee_slot` and `fee_slot_supply` (32 bytes,
all zero). `vob-market-layout23.bin`, which only the benchmark tests read,
was re-encoded for both changes at once.

Layout 24 stores every price as a `u128` `*_e18` field at `PRICE_SCALE`
(1e18): the AMM center, price EMA, last-trade and launch reference prices,
the deferred controller center, the last marginal observation, the oracle
observation's price and confidence, the four risk price EMAs, both cached
spots and both hLP vaults' cached settlement prices. The captures stored
these as whole-nad `*_nad` fields; the script restates each in its `*_e18`
field times `PRICE_SCALE / 1e9`, so every price keeps its real value. The
fourteen u64 prices widen by 8 bytes each. The five i32 price-EMA fractions
of layout 23 are replaced by five i32 remainders, `*_price_ema_remainder_nad`
in billionths of an e18 unit, each beside its EMA; the captures stored
whole-nad EMAs, so every remainder is zero. The SDK batch's swap-preview returns are re-encoded the same
way. The fixtures were renamed from `*-layout23` to `*-layout24`. The curve
cache's four square-root bounds, renamed `*_sqrt_price_e18`, move from
`sqrt(price) * 1e9` to `sqrt(price) * 1e18` by the same factor; every captured
cache is a CPMM with zero bounds, so their bytes do not change.

Layout 25 appends the outflow circuit breaker state to `Market` (299
bytes) and the guardian list (five keys) and outflow cap share to
`FutarchyAuthority` (162 bytes). The breaker starts empty in every Market fixture: no floor, no level,
no operator cap, no stored leverage vault keys, unpaused. The only other
changed byte is the layout version (24 to 25), so each `*-layout25.bin` is
its `*-layout24` predecessor with byte 429 set to 25 and 299 zero bytes
appended; the SDK batch fixture's Market account is re-encoded the same way.
`vob-authority-layout25.bin` is `vob-authority-layout18.bin` with a
one-member guardian list (the smoke suite's first guardian, four default
slots) and a 1,000 bps cap share appended. The Market fixtures were renamed from
`*-layout24` to `*-layout25`; the layout-18 authority remains as provenance.

Historical reserve, debt, price and observation inputs otherwise remain
unchanged. These are test-data conversions, not deployed-account migrations.

| Derived fixture | SHA-256 |
|---|---|
| `vob-authority-layout18.bin` | `97a0e7fe8b29e9648edaaa69c14c7edaf2a8d4e406aaf108fe67e0a375ef1f6a` |
| `hlp-entry-layout18.bin` | `eb0a5abbf7a4cd4fb97923bb9b1587302793f8f0c7e2504c3995b56fdfa49db1` |
| `vob-market-layout18.bin` | `a34a83f434faeb198e08bce86e401eea7530b8932c279ceb0899f61805286150` |
| `hlp-entry-funding-layout18.bin` | `4b8f2d79d57dc8c0e2c2aa204077d3f56bee2b4d60344b67531082dd10c8aede` |
| `hlp-entry-layout19.bin` | `e59093281c392ff5466ef0e02173b4b266f4201f9175c38e8ba11cb1b7011b1c` |
| `vob-market-layout19.bin` | `654868b6d03cb7463a9f2e16d68800ed29718aa95745e69918f80008a95f04a7` |
| `hlp-entry-funding-layout19.bin` | `4c82944234e92dbc8b7e5eb9b1a49791543d49b90c3f7bbffb46db04d07907df` |
| `hlp-entry-funding-layout25.bin` | `987077412d366018aac32f83dc81a6962582fa1e9b0a080d979a5d7a126c7de0` |
| `hlp-entry-layout25.bin` | `4094dc257f817fbdc9a3bdb7bc658a226c0604577e6c21857a8555ce435c8a0b` |
| `vob-market-layout25.bin` | `921fd797820673b6dbc68d148104cdfcd41ccebab926783416ab1c4199ebe020` |
| `vob-authority-layout25.bin` | `3b8a4d4878ae18d712032c1f14de282b067c26cf0918ae1e7c19c5ede225d476` |

## Indexed-funding hLP entry snapshot

`hlp-entry-funding-layout13.bin` is the unchanged public Market account for
`4iuoB4WsTEsv4gnwY6RZnwgaHWqYCAwCbaLswJjbwgSa`, captured on Solana devnet at slot
519889239 after the November 2026 operator release. It includes the account
discriminator and contains no wallet keys. The base vault is empty; the quote
vault has nine hLP tokens and accrued funding that requires settlement. Tests
use the derived `hlp-entry-funding-layout24.bin`, accrue that exact slot and
exercise both first and repeat deposits, credited-interest ownership, share-value
protection and the post-entry hedge.

On 2026-12-22 the layout-25 Market fixtures and the SDK batch fixture gained
each side's `parked_payout_liability` (8 bytes each, zero), the reserve-vault
atoms owed to leverage positions from closes the outflow breaker parked.
Every other value is copied unchanged.

## Price-integrity hLP exit snapshot

`price-integrity-hlp-exit.bin` is a synthetic Market (Borsh, no account discriminator, no keys) that `price_integrity.rs`'s random interleavings reached with `PI_SEED=1 PI_CASES=120` (case 12: 8/6 decimals, a 50x curve, a quote hLP vault, unpriced remainders on both axes after earlier write-offs). `an_hlp_exit_after_interleaved_losses_keeps_the_price` replays the quote vault exit of 250,000,000 receipts at slot 151082 from it. It is a regression input, not market data.
