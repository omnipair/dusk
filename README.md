<p align="center">

Current loss and fee specification: [junior-first credit loss waterfall](docs/CREDIT_LOSS_WATERFALL.md).
  <img src="assets/omnipair-dusk-hero.png" alt="Omnipair V2 (Dusk)" width="100%" />
</p>

> **Experimental software.** Omnipair V2 (Dusk) is unaudited, incomplete, and under active development. It is published for research, review, and testing only. Do not deploy it to mainnet, integrate it in production, or use it with real funds until the implementation, tests, audits, and launch process are complete.

> **2026-12-27:** the warning above predates launch. Dusk and its leverage delegate now run on Solana mainnet (program IDs below) and remain experimental; audit rounds and open items are recorded in [docs/AUDIT_CLOSEOUT.md](docs/AUDIT_CLOSEOUT.md). Release 2.1.0 is the next upgrade: see [CHANGELOG.md](CHANGELOG.md) and [docs/releases/2.1.0.md](docs/releases/2.1.0.md).

# Omnipair V2 (Dusk)

**Dusk** is the Omnipair V2 protocol architecture: an oracle-less lending
protocol on Solana.

Dusk is the next generation of Omnipair: a standalone market program that brings swaps, lending, yield-bearing liquidity, leveraged LP vaults, and isolated spot-margin leverage into one capital-efficient protocol without relying on external price oracles.

## Overview

Omnipair's GAMM (Generalized Automated Market Maker) combines an AMM with an integrated lending market. Dusk markets can use exact constant product or the optional oracle-less Dusk Concentrated AMM with amplified near-center depth and exact CPMM tails. Liquidity providers deposit both sides of a pair, traders swap against the unified reserves, and borrowers can use one side of the market as collateral to borrow the other.

Dusk keeps that core Omnipair GAMM idea and rebuilds it around a market-native account model:

- **Oracle-less markets**: pricing and risk use in-protocol reserve state, EMA books, and conservative settlement references instead of external oracle feeds.
- **Optional autonomous concentration**: the Dusk Concentrated AMM concentrates depth around an internal center and recenters only through its funded bounded controller during genuine user operations. The operator can schedule guarded ramps to or from exact CPMM.
- **Path-aware bounded fees**: an outward divergence surcharge targets trending inventory stress while a separate volatility surcharge prices repeated chop. Each component has an explicit gross-input budget, and aggregate fees can never exceed 50% of the trader's input.
- **Unified liquidity and lending**: LP inventory backs both swaps and borrow demand, letting capital serve multiple protocol flows.
- **Standalone Dusk program**: Dusk has its own program ID, IDL, account model, event surface, and SDK helpers.
- **Yield-bearing LP shares**: `srLP` represents a two-sided liquidity claim while reserve-side yield is checkpointed through base and quote growth indexes.
- **Leveraged LP vaults**: base and quote `hLP` mints are aggregate hedged LP vault shares that target one-sided market exposure while their srLP ownership and funding debt are reconstructed at the trader's quoted endpoint.
- **Isolated leverage**: traders can open market-local leverage positions that borrow one side, swap through the GAMM, hold the opposite side as collateral, delegate TP/SL close execution, and liquidate through the same reserve accounting.
- **Permissioned referral revenue sharing**: Futarchy-listed referrers can bind to new borrow or leverage debt and earn a configured share of the DAO's realized interest revenue without changing borrower debt or rates.
- **Cached risk books**: risk checks roll EMA values from cached observations so settlement does not depend on a same-instruction manipulated spot.
- **Permissionless atomic liquidation**: buyers receive collateral and owe a fixed net payment in the same transaction. Partial fills of at most half the debt come first, with a 0.5–5% discount based only on current health, without a registration transaction. A position insolvent at the EMA price can also be written off whole through the internal AMM, for a caller reward capped at 1%, with junior-first credit-loss absorption; there is no mandatory auction wait. No write-off moves the executable price.

## How It Works

Each Dusk market is defined by a base mint, quote mint, and market parameters. The market records principal reserves, fee and interest liabilities, borrower debt, yield accounts, and aggregate hLP vault state.

```text
Liquidity providers
  deposit base + quote
  receive srLP
  claim swap fees and borrow interest through yield indexes

Traders
  swap base <-> quote
  pay swap fees in the input asset; the LP-owned share is claimable yield
  trigger O(1) hLP vault checkpoints when needed

Borrowers
  deposit collateral
  borrow the opposite market asset
  receive a stored liquidation CF under V1-style dynamic underwriting

hLP users
  deposit one market asset
  receive aggregate leveraged LP vault shares
  close by burning hLP and settling the vault's funding debt

Leverage users
  deposit margin in one market asset
  borrow the same debt side internally
  swap borrowed notional into the opposite collateral asset
  repay, unwind, or get liquidated against market-local reserves

Referrers
  are listed by Futarchy as protocol-wide ReferralPartners with an interest share
  bind that partner when a borrower or leverage user opens new debt
  accrue a share of realized DAO interest revenue per market and mint
  claim accrued revenue to the partner's designated recipient

Market operator
  starts as the market deployer
  announces one atomic bundle of settings with a public exit notice
  transfers authority to another wallet or an external governance program PDA
  holds no custody or withdrawal rights over LP principal
```

## Token Model

Dusk markets use Token-2022 mints for protocol LP surfaces:

| Token | Meaning |
| --- | --- |
| `srLP` | Floating two-sided LP share for normal liquidity providers |
| base `hLP` | Aggregate leveraged LP vault share targeting base exposure |
| quote `hLP` | Aggregate leveraged LP vault share targeting quote exposure |

Normal LPs enter with `add_liquidity`, depositing both assets at the current market ratio:

```text
asset_claim = user_srlp_shares * live_reserve / total_srlp_supply
```

Swap fees are paid in the asset the trade pays in. The LP-owned base fee and non-retained dynamic surcharge are claimable yield, never reserve principal; LPs who want to reinvest claim and deposit again. Swap-fee liabilities stay physically in the reserve vault as `swap_fee_custody_balance`, outside executable `cash_reserve`, while the interest ledger records claims payable from available reserve cash. Public-borrow interest uses the all-srLP growth lane, while hLP funding interest uses a separate non-hLP denominator and source-specific rounding carry. The LP owner, designated yield recipient, or separately designated harvest authority may trigger `harvest`; payment goes only to the recipient's canonical associated token account. Only the LP owner may change the recipient or set, rotate, and revoke the harvest authority. Dynamic surcharge retained while recenter protection is being funded enters a custody-backed, non-quoteable Base/Quote bucket; a later admitted recenter deploys that bucket, and ordinary srLP withdrawals cannot claim it.

## Isolated Leverage

Dusk also includes isolated spot-margin leverage. A leverage position is a market-local account owned by the user:

```text
user margin + isolated borrow
  -> internal GAMM swap
  -> collateral held in a leverage collateral vault
  -> debt tracked in isolated debt buckets
```

Users can increase or decrease exposure, add or remove margin, close the position, or be liquidated if symmetric-EMA equity falls below the position's stored maintenance requirement. Isolated debt contributes to utilization and interest accrual, but it is kept separate from normal borrower debt and hLP vault debt.

Leverage stores liquidity-scaled maintenance bands and an entry-equity obligation
per position. Other traders and LP activity do not passively change those terms.
New risk uses progressive size margins and aggregate same-side exposure across
all owners; margin extraction retains the admission obligation. Partial closure
releases it proportionally. The former fixed 2% unwind-impact admission guard is
removed; executable and reference equity checks still apply. See the
[stored-margin contract](docs/STORED_LEVERAGE_MARGINS.md).

Owners can also approve a leverage delegate program for a position. The delegate flow uses a before-hook approval and after-hook settlement approval, so keepers can execute bounded partial or full take-profit and stop-loss closes. Dusk pays a bounded protocol fee and executor incentive from the realized residual, then sends the remainder directly to a token account owned by the position owner. A delegate cannot redirect the owner's payout to its own custody.

## Permissioned Referral Revenue Sharing

Futarchy may list any wallet or application as a referrer and configure its share of protocol interest revenue. A listed partner can be supplied when a borrow debt side is first opened or when a leverage position is opened. Dusk snapshots the capped share at that point. The partner and snapshotted share remain bound until the debt side is fully repaid or the leverage position closes; increasing existing debt cannot replace or reprice them. Deactivating a partner blocks new bindings only, so existing positions retain their agreed referral economics.

Referral never increases principal, debt, interest, LTV utilization, or liquidation risk. Borrowers receive and owe the same amounts as unreferred borrowers. Each debt share earns protocol markup at the rates in effect while the borrower holds it. When shares are retired, the partner earns its bound share of their historical markup on the interest actually paid. The partner's ledger carries fractional commissions and any whole atoms that exceed the available protocol cash. Every payment funds at most the protocol cash collected for that payment. Later changes to the partner, cap or active status apply only to new bindings.

Each `ReferralAccrual` is scoped to one partner, market, and asset mint. Funds remain in the reserve vault while the account records the claimable liability. The partner authority may rotate its designated recipient, and `claim_referral_interest` pays that recipient using the asset mint's SPL Token or Token-2022 program.

## hLP Vaults

Each market maintains two aggregate hLP vaults:

- `hLP_base`: users deposit base and the vault funds the quote leg.
- `hLP_quote`: users deposit quote and the vault funds the base leg.

Opening an hLP position mints vault shares against current aggregate vault NAV, including the hLP-owned srLP claim on accrued public interest. A cached settlement price or NAV does not set the deposit share price. The target-side deposit is reserve cash; the funded side is tracked as hLP funding debt and an explicit hLP live-reserve component:

```text
user target asset
  -> hLP vault records opposite-side funding debt
  -> market credits balanced live reserves
  -> vault receives srLP
  -> user receives hLP_target
```

Closing burns hLP shares, removes the vault's proportional srLP liquidity, repays funding debt, realizes any interest from borrowed-side cash, and returns remaining target-side inventory to the user.

hLP funding debt bears the full indexed borrow rate without a self- or
cross-hLP rebate. Dusk fixes ownership when funding interest accrues. After reserving the protocol markup and crediting the operator, it allocates the LP share to junior and eligible ordinary srLP. Both hLP vaults are excluded from the senior allocation of funding interest. Public-borrow interest also credits vault-held srLP. A later payment restores reserve cash available for claims. Transferring a receipt checkpoints the sender and recipient against the published growth index.

Active hLP uses the market's exact applied CPMM or concentrated curve. For an
active-hLP swap or swap-like leverage operation, Dusk freezes the ordinary
trader-facing reserves, quotes the trade and fees on that curve, then
reconstructs both hLP vaults' srLP ownership and indexed funding debt
algebraically at the accepted endpoint. A live-basis srLP burn also realizes the
burned shares' accrued-but-unpaid interest entitlement inside that integrated
endpoint calculation.
The accepted path bounds each vault's deposited-asset principal plus frozen
public-interest claim to the larger of one raw target atom and one part per
million of its operation-start economic NAV. hLP funding interest is excluded
because neither hLP is eligible for that source. A material unconverged or cap-bound
worsening swap fails closed. Every positive funding transition also keeps
aggregate indexed hLP debt within the borrowed asset's current cash. If passive
funding growth exhausts the vault, `close_insolvent_hlp` retires its srLP,
applies caller-bounded junior/senior loss allocation, and pays a bounded caller
bounty from recovered funding interest before crediting the remaining interest
to ordinary srLP.

When one hLP vault has negative executable value, Dusk freezes that vault's
automatic hedge, retaining its shares, funded reserve and indexed debt as an
explicit claim. Spot swaps continue on the remaining executable curve and the
other hLP vault keeps its hedge. A frozen vault cannot make an ordinary exit
that would leave its deficit with the remaining holders. Its permissionless
terminal close uses the junior-first principal writeoff waterfall,
with eligibility determined by its current-slot linear symmetric-EMA value. Native terminal
recovery values the target claim through the same symmetric-EMA,
`curve_depth_ema_nad`, configured-concentration and full-fee reference curve as
other internal emergency liquidations; it does not use the live reserve ratio
to determine repayment or writeoff. Since 2026-12-16 the close keeps the
priced point it found: the absorbed collateral stays as unpriced inventory,
which the depth refill returns through trading, so no post-close arbitrage is
opened (`programs/dusk/README.md`, "Losses never move the price"). External flash terminal recovery instead uses the buyer's actual fixed
payment and the borrowed-token srLP claim frozen at begin, so routing collateral
through Dusk in the middle cannot move the session's recovery accounting. Once closed, holders can burn their hLP receipts for zero principal
payout; the SDK can compose the close and burn in one transaction. A frozen
vault whose value recovers can use funded flash rescue to restore its hedge and
permit an ordinary holder exit, even if its debt gap is below the usual rescue
threshold. srLP deposits wait while a vault is frozen; srLP exits never do.

**2026-12-27 (release 2.1.0).** Each rebuild settles a vault exactly: its debt is
fixed first, in whole debt steps just below what its srLP claims of the borrowed
asset, and its srLP shares then follow from equity and debt together at the
trade's end price, so its equity is conserved and nothing passes to or from the
other LPs. The part of a share it cannot hold is credited to its holders as
interest. The trade that makes a vault rebuild pays the last part of an atom of
rounding; hLP entries are priced on the vault's exact NAV; every swap settles all
the funding the vaults owe, and an exit given both vaults' srLP accounts settles
it first. hLP deposits have a daily funding limit (30% of the borrowed asset's
borrow depth). See `programs/dusk/README.md`, "Exact settlement", "Settlement
rounding" and "Daily hLP funding limit".

Between rebuilds a vault's srLP claim follows the reserves while its debt does
not, so after a write-off, a flash close, a bucket entry or a release it holds
more or less of its borrowed token than it owes (its residual) until a rebuild
settles it at the mark. srLP entries and exits beside a vault are priced
against the ordinary srLP's book at the mark, and an hLP exit settles its part
of the residual at the mark instead of selling it on the curve: each is paid
what it would be after a dust swap, and no exit leaves a vault's residual
without the tokens to settle it. Pro-rata exits could halt swaps
(`programs/dusk/README.md`, "srLP Liquidity").

So that no move prices a residual at a mark the mover picks, an srLP entry or
exit (and the junior seed compound and archive) passes the srLP mint and both
vaults' srLP accounts first in its remaining accounts: it then rebuilds the
vaults first, and an entry that leaves a residual (beside a held bucket)
rebuilds after itself. Without them it is refused while a residual is pending,
until any swap rebuilds; the SDK always passes them. A terminal close
rebuilds the surviving vault the same way, and refuses only where it would
halt swaps or leave an interest deficit while a flash close could run on cash
right now; otherwise it closes as on 2.0.0, so some close always runs. One limit
remains: where the funding a vault owes exceeds what ordinary srLP holds of its
borrowed token, swaps and that vault's exits wait for an srLP deposit of about
the owed funding per side (accepted; anyone can make it, and the holder can
deposit, exit and withdraw in one transaction).

A direct Token-2022 hLP burn forfeits the principal backing those receipts. Dusk checkpoints holder yield, reconciles the live mint supply and counts the forfeited units separately when pricing deposits and redemptions. On the last withdrawal it closes the hedge, pays the holder their share of principal and books the forfeited share as protocol revenue. A terminal liquidation credits live holders only their fraction of any surplus. Forfeited surplus that cannot be collected in cash stays in the pool. If all receipts are burned directly, anyone can settle the orphaned vault for protocol revenue. Use Dusk's withdrawal instruction to redeem principal.

## Risk Model

Dusk is designed around market-local risk accounting:

- Lending is isolated by market.
- Individual health and liquidation use all collateral held by the position and its stored liquidation CF, which `borrow` and `withdraw_collateral` re-issue for the collateral that remains.
- No action is gated on market health; there is no market health floor. Market-wide risk is priced: new borrowers' CFs shrink as existing debt crowds the pessimistic curve, the borrow rate rises with utilization, and junior takes losses first. LP exits are cash-gated, and the LPs who stay carry what an exit leaves behind, junior first (`programs/dusk/README.md`, "Market health is priced, not gated").
- Debt-capped global-health contributions improve new-borrow underwriting without locking collateral or changing existing terms.
- Pessimistic depth is the lowest of observed curve depth, its EMA and a one-way admission depth that falls with depth at once and recovers with at least a six-hour half-life, so liquidity added for a transaction or a few minutes cannot underwrite new debt and liquidity held for hours underwrites only part of it. Public borrowing uses only the full-range CPMM tail at the lower of symmetric and directional price EMAs. Borrowing and leverage liquidatability use linear symmetric-EMA value. Ordinary flash payment is fixed from that value and the bounded discount. Emergency AMM settlement opens only for positions insolvent at the EMA price; its execution price does not make a reference-healthy position liquidatable.
- Isolated leverage has its own position state and debt buckets.
- Price and risk books use cached EMA state to reduce same-transaction spot manipulation.
- hLP entries price shares from current economic NAV. The hedge-state and funding checks still apply; accrued public interest is included in share value but excluded from executable AMM reserves.
- Swaps stay live when hLP leverage-up is cash-constrained; unexecuted rebalance is stored as `residual_exposure`.
- Public lending `borrow` has no daily limit of its own: the outflow circuit
  breaker meters it, and borrows share a capped part of each day's outflow
  with payouts. hLP deposits have their own daily funding limit.
- The borrow admission floor, the outflow breaker, junior backing, and LP
  socialization bound how losses move through the system.

## Instruction Surface

Dusk exposes simple market actions:

```text
initialize_market
initialize_yield_accounts
initialize_lp_transfer_hook
set_market_reduce_only
lower_outflow_cap
announce_operator_change
execute_operator_change
resolve_operator_change
initialize_operator_revenue
claim_operator_revenue
add_liquidity
open_liquidity_gates
remove_liquidity
set_yield_recipient
set_harvest_authority
harvest
swap
close_insolvent_hlp
deposit_collateral
withdraw_collateral
borrow
repay
configure_referral_partner
initialize_referral_accrual
set_referral_recipient
claim_referral_interest
preview_liquidation_health
preview_flash_liquidation
begin_flash_liquidation
settle_flash_liquidation
preview_emergency_liquidation
emergency_liquidation
deposit_single_sided
withdraw_single_sided
open_leverage
close_leverage
delegated_close_leverage
increase_leverage
decrease_leverage
add_leverage_margin
repay_leverage
withdraw_repaid_leverage
create_leverage_delegation
update_leverage_delegation
close_leverage_delegation
preview_market
preview_outflow
preview_hlp_order_trigger
preview_add_liquidity
preview_swap
preview_borrow_capacity
preview_borrow_position
```

Futarchy and protocol revenue administration:

```text
init_futarchy_authority
update_futarchy_authority
update_protocol_revenue
update_revenue_recipients
update_protocol_auction_config
update_protocol_auction_recipients
configure_protocol_auction
set_global_reduce_only
configure_outflow_breaker
settle_protocol_auction
```

Each market has one operator, initially its deployer. LP receipts have no voting,
election, cancellation or configuration rights in Dusk. A separate governance
program may hold the operator PDA and implement its own voting, token or futarchy
policy. See [the operator specification](docs/MARKET_OPERATOR.md).

Every bundle waits the maximum junior exit notice plus one protocol day:
4,752,000 scheduled slots. Only one bundle is current; replacement restarts the
complete notice and makes the previous announcement unexecutable. Announcing a
change does not escrow LP tokens or block withdrawals. Permissionless execution
checks the immutable intent, operator epoch, settings revisions, execution window
and both sides' utilization below 80%.

Seven typed families cover fees, concentration, interest-controller dynamics,
price/depth EMA half-lives, daily limits (outflow cap and hLP funding), adaptive centering and junior
income allocation. Oracle sources/policy and initial APR are creation-only.
Borrowing has a fixed 1% APR floor, no configurable economic ceiling and a
12-hour–30-day adaptation half-life. Concentration changes ramp over at least one
protocol day, with guarded intermediate steps and 0.1×–10× targets. Automatic
centering uses an adaptive EMA step, never past executable spot, with
funded-profit protection.

Protocol-auction settlement always specifies both `lane` (`fee` or `buyback`)
and `source` (`swap` or `interest`). The source is never inferred: swap revenue
is sold from reserve-vault custody and debits the matching swap-fee liability;
interest revenue is paid from available cash in the same reserve vault and debits the
matching interest-fee liability.

Fee auctions use continuous virtual constant-product pricing, following
[Inverse's DBR auction](https://github.com/InverseFinance/dbrAuction/blob/main/src/Auction.sol).
Governance calls `configure_protocol_auction` independently for each market,
sold asset, lane and source. It sets the accepted mint, two positive virtual
reserves in raw token atoms, and sold-token atoms streamed per nominal protocol
day. An omitted accepted mint uses the lane default. Existing curves retain
their accepted mint when the default changes. Recipients and payment splits
remain governed per lane and apply to subsequent settlements.

With sold reserve `s`, payment reserve `p` and streamed virtual inventory `e`,
the current reserves become `s + e` and `ceil(p * s / (s + e))`. Buying `b`
net sold atoms costs `ceil(current_p * b / (current_s - b))`, then subtracts
`b` from virtual inventory and adds the payment to the virtual payment reserve.
Waiting lowers the price; purchases raise it. There is no EMA reference, price
floor, fixed-duration auction, or external reference-market account. Integer
rounding preserves a positive payment and the constant-product invariant.

The clock starts at governance configuration, even before the first fee
arrives or the first purchase succeeds. Fee arrivals and empty actual inventory
preserve the curve. Fractional streaming carries across purchases; rejected
settlements leave state unchanged. Time uses `Clock.slot` and
`TARGET_MS_PER_SLOT`, consistent with Dusk's other economic timers, so a
protocol day is nominal rather than measured wall-clock time. Reconfiguration
explicitly replaces that curve's reserves, rate and payment mint at the current
slot. A zero rate stops streaming while allowing purchases.

Virtual inventory creates no tokens or spendable custody. A purchase must fit
both the selected actual fee liability and the virtual inventory, and cannot
exhaust the virtual sold reserve. Token-2022 sold-asset transfer fees reduce the
bidder's received amount; the curve prices that net output while the liability
and custody are debited gross. Accepted payment mints must be fee-free. The SDK
exports `quoteProtocolAuction` for exact integer payment quotes; callers still
need to check actual inventory and supply a `maxPaymentAmount` limit.

Each lane pays a v1 revenue wallet as its treasury: the fee lane pays the
futarchy treasury and the buyback lane pays the buybacks vault.
`update_revenue_recipients` and `update_protocol_auction_recipients` set the
wallet and its lane's treasury together, and every lane reroute emits
`ProtocolAuctionRecipientsUpdated`. A lane's `treasury_bps` and
`staking_vault_bps` split each payment between that wallet and the staking
vault. There is no percentage split across the three wallets: v1's revenue
distribution is removed, and the team treasury receives the market
creation fee.

The staking share of each payment rounds down, and the curve carries the
fraction (`staking_remainder_bps`) into the next settlement, so splitting a
purchase never moves staking proceeds to the treasury. The carry is
worth under one atom: a change to `staking_vault_bps` keeps it, and
reconfiguring the curve clears it. Pass the curve's `stakingRemainderBps` to
`quoteProtocolAuction` for the exact split; the payment amount does not depend
on it.

A recipient with a nonzero share of the payment cannot bid on its lane, since
part or all of its payment would go to itself. Revenue recipients cannot be the
default key: it can never sign a token transfer, so fees sent there would be
locked. A staking vault with a zero share may stay unset; settlement then
accepts any token account of the accepted mint, such as the treasury's, as
`staking_vault_payment_account`, since it receives nothing.

## Integrator Notes

Dusk is a standalone program and should be integrated through its own IDL, program ID, and market account model:

- Use the Dusk IDL and market PDAs for markets.
- Do not sort Dusk market mints client-side. The creator's `base_mint` and `quote_mint` order defines the market and its price direction.
- Treat srLP and hLP mints as distinct Token-2022 token concepts. srLP is the two-sided normal LP token; hLP tokens are aggregate leveraged LP vault shares.
- Use the referral builders for referred debt actions so the partner and accrual PDAs are included atomically.
- Use `dusk.operator` for announcements, execution, cancellation and accepted authority transfers; external governance signs through its PDA.
- Consume Dusk events from the standalone IDL, including market, liquidity, swap, debt, liquidation, yield, hLP, leverage, leverage-delegation, and referral events.

## Core Invariants

Dusk keeps a live reserve coordinate for each side of the market:

```text
R_live[i] = R_cash[i] + D_cash_backed[i] + R_hLP_live[i]
```

where `i` is base or quote. Without hLP live depth this collapses to the V1 GAMM reserve invariant:

```text
R_live[i] = R_cash[i] + D_cash_backed[i]
```

That gives Dusk the same normal lending behavior as V1: cash-backed borrow decreases cash and increases debt by the same amount, so borrowing does not move the GAMM price.

```text
borrow a:
  R_cash[i]        -= a
  D_cash_backed[i] += a
  R_live[i]         unchanged
```

hLP adds a synthetic live-reserve coordinate. Indexed hLP funding accrues interest and counts toward shared junior coverage. Cash utilization measures fixed loans and isolated leverage.

```text
D_total[i] = D_cash_backed[i] + D_hLP_funding[i]
```

Only `D_cash_backed` expands `R_live` through normal cash-backed interest accrual. hLP funding interest is carried as a full hLP debt/NAV cost and is paid only to non-hLP srLP after the frozen protocol and operator allocations. Automatic deleverage carves the payment from the paying hLP's borrowed-asset srLP burn leg rather than applying an additional shared-live debit. If that leg is short, the exact applied curve converts only the required part of the payer's target leg into the borrowed asset.

When both assets carry the same proportional unpaid-interest load, hLP
rebalancing moves both executable reserve sides proportionally:

```text
dR_hLP_live[base]  / R_live[base]
= dR_hLP_live[quote] / R_live[quote]

P = R_live[quote] / R_live[base]
P' = P
```

That special case preserves spot, but not depth: finite swap quotes can change
when hLP live depth changes. A live-basis srLP burn also realizes the burned
shares' unpaid-interest entitlement. If that entitlement is asymmetric across
the assets, executable reserves move non-proportionally and the quote starts
from the resulting price, exactly as for ordinary srLP redemption. Swap-triggered
hLP updates are therefore quote-aware and O(1), and never iterate over user
positions.

Other invariants:

- srLP supply is backed by reserve-side principal accounting.
- No operation mints srLP without corresponding reserve value.
- srLP principal reserves exclude reserve-custodied swap-fee liabilities and credited interest claims.
- Physical reserve custody is at least `cash_reserve + swap_fee_custody_balance + base_hlp_backing_inventory + quote_hlp_backing_inventory`; the backing-inventory terms are reserved fields that no transition credits, so they are always zero. Protocol transitions conserve the accounted amount exactly; unsolicited donations remain non-executable. Interest claims are paid from available reserve cash against the interest ledger.
- Synthetic hLP live reserve is not directly withdrawable cash; swaps, withdrawals, debt repayment, and interest realization are still constrained by cash reserves.
- Funding increases on hLP deposits must fit within current borrowed-asset cash. Automatic rebalances can exceed that cap to keep each vault hedged. Terminal exhausted-vault recovery is separate and permissionless through `close_insolvent_hlp`, with a caller-supplied socialized-loss bound.
- Dusk does not enforce `R_hLP_live[i] <= D_hLP_funding[i]` per asset; hLP live depth is a balanced GAMM coordinate, not a standalone per-asset liability.
- hLP debt shares stay matched to aggregate hLP vault funding debt.
- hLP operations never use srLP-denominated debt.
- Isolated leverage debt contributes to utilization without contaminating normal borrower health checks.
- Referral binding never changes principal, debt, interest, health, or liquidation terms; referral claims are bounded liabilities carved from realized protocol interest revenue.
- Referral claims can only debit the matching `ReferralAccrual` from its market reserve and pay a token account owned by the partner's current designated recipient.
- Leverage collateral vault balances are matched by open leverage position collateral accounting.
- Delegated close requires both a close approval payload and a settlement approval payload from the approved delegate program.

## Changed Invariants From GAMM V1

The core GAMM reserve/lending relationship is preserved, while the swap invariant is now configurable:

- The market is still priced from in-protocol reserves, not external oracles.
- One-times `peak_amplification` with zero widths is exact V1-style CPMM; larger values add concentrated depth while preserving a nonzero full-range CPMM tail.
- `core_half_width` sets the full-depth region around the sticky center and `fade_width` sets the half-depth shoulder before the tail. The tail/concentrated allocation is derived from these widths and `peak_amplification`; fee, EMA, and recenter controls remain separate.
- Swaps and leverage use the live applied curve. Public borrowing uses a
  full-range-tail CPMM shadow; lending liquidatability is linear at the
  symmetric price EMA. Ordinary flash settlement binds a discounted EMA payment;
  emergency settlement uses the live concentrated curve within explicit health
  and partial/full-close permissions. See [the liquidation contract](docs/LIQUIDATION_DECISIONS.md).
- Normal borrow and repay paths still preserve `R_live = R_cash + D_cash_backed`.
- Cash constraints still matter: virtual depth can quote, but only cash can leave vaults or settle realized liabilities.
- LP minting and burning still use the V1-style proportional reserve math with permanently locked minimum liquidity.
- LP-owned base and distributed dynamic fees are claimable and never enter ordinary principal. Claimable swap fees stay reserve-custodied outside executable cash, while borrow-interest claims are paid from reserve cash.
- Dynamic surcharge may be retained for protected recentering or distributed as claimable yield; those buckets are accounted separately.

Dusk extends the invariant set where hLP needs curve-aware one-sided hedging:

- V1 had no hLP component, so `R_hLP_live = 0`.
- Dusk allows only hLP transitions to mutate `R_hLP_live`.
- hLP leverage-up/deleverage uses the same live-basis share accounting as srLP redemption. It changes only depth when unpaid-interest loads are proportional, and otherwise also reprices the executable curve before the authoritative quote.
- hLP funding pays the market rate and consumes junior coverage. The cash cap constrains new deposits, and `close_insolvent_hlp` handles a terminal exhausted-vault waterfall without allowing loss to reach original principal.
- Cash-constrained hLP leverage-up does not block swaps; unexecuted rebalance is carried as `residual_exposure`.

## Program ID

| Status | Program ID |
| --- | --- |
| Dusk mainnet (declared in source) | `Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr` |
| Leverage delegate mainnet (declared in source) | `DeLeg2Ls6rAdG8z3tgt8u8XKJh3La96zVFX2GFYaRsim` |
| Dusk layout-16 devnet | `9gEvWS1Vqxmd9qr9w5KpEN2PGcn9DN1rE5NptD1ZcqXH` |
| Leverage delegate layout-16 devnet | `5yeZJw1bNer5jq4GVNa7ifsgnM7ivxXQLCK6ro8EJ3Ue` |
| Devnet faucet | `EMmV9HKeQndxFd4duqp65rUSjikVWCPakBH1UjJJ32dz` |

## Verification

Core Omnipair V2 (Dusk) verification gates:

```bash
node scripts/prepare_build.js
anchor build -p dusk
anchor build -p leverage_delegate
cargo fmt --all -- --check
yarn check:hygiene
yarn check:code-shape
yarn check:clippy
cargo test -p dusk
cargo check -p dusk --lib --features production
cargo test -p dusk --lib --features production
cargo test -p leverage_delegate
cargo test -p faucet
yarn typecheck
yarn build:litesvm
yarn check:build-identity
npm run check:dusk-sdk
DUSK_REQUIRE_COMPLETE_CU_BASELINE=1 yarn test-litesvm:no-build --forbid-pending
```

For a Dusk or leverage-delegate interface change, run
`npm run prepare-idl --prefix packages/dusk-sdk` after both Anchor builds and
commit the regenerated SDK IDL and type files after `npm run check:dusk-sdk`
passes.

Formal verification (Lean proofs of the arithmetic and the hLP settlement, recorded comparisons of the models with the shipped Rust, Kani harnesses and Z3 width proofs) lives in `formal/`; [the formal verification report](docs/FORMAL_VERIFICATION.md) gives every result, what is proved, bounded, tested or assumed, what is not covered, and how to reproduce it.

On a clean checkout, run `node scripts/prepare_build.js` before any Anchor command. [Anchor 0.31.1's configuration discovery](https://github.com/coral-xyz/anchor/blob/47284f8f/cli/src/config.rs#L543) otherwise creates new program keys and rewrites the declared IDs when `target/deploy` is absent. The `yarn build:litesvm` and `yarn v2:build-*-devnet` commands include this preparation. `yarn check:build-identity` exercises Anchor in a disposable fresh workspace and verifies that the source declarations and devnet configuration stay unchanged. No local RPC or validator is required.

## Security And Status

Dusk is the standalone market program for Omnipair V2.

Before Dusk is treated as production-ready, it should complete final security
review, release artifact verification, and owner signoff for app, SDK, indexing,
analytics, aggregators, and deployment.


### Proposed USDv Token-2022 compatibility (unreleased)

Asset mints may carry confidential-transfer mint configuration while Dusk uses only public token balances, permanent delegate, pause, mint-close authority and default account-state metadata. A transfer-hook extension is accepted only while its program is unset; an issuer that activates it can make the asset unavailable. Non-transferable tokens remain unsupported. LP receipt policy is separate and unchanged.

Issuer freeze/pause/delegate powers are retained, including the ability to block transfers or remove vault assets outside Dusk instructions. Enabling a mint does not neutralize those powers or repair resulting custody losses. This proposal requires the separate token-policy audit and release decision before merging or upgrading either program. It does not remove extensions from third-party mints.
