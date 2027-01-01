# Omnipair V2 (Dusk)

Current loss and fee specification: [junior-first credit loss waterfall](../../docs/CREDIT_LOSS_WATERFALL.md).
Current interest specification: [coverage-based borrow-rate controller](../../docs/BORROW_RATE_CONTROLLER.md).

Dusk is the standalone market program for Omnipair V2. It uses market terminology, floating yield LP shares, aggregate hedged LP vault accounting, isolated spot-margin leverage, a bounded market-operator model, and an optional oracle-less Dusk Concentrated AMM. See [`CONCENTRATION.md`](./CONCENTRATION.md) for the curve, recentering, fee, and protected-liquidity specification.

See [`COMPUTE_BENCHMARKS.md`](./COMPUTE_BENCHMARKS.md) for current named-path
regression ceilings and explicitly dated, commit-bound full-instruction
snapshots. The vendored public IDL in `packages/dusk-sdk/src/idl_v2.json` is the
source of truth for the current instruction set.

See [`AUDIT_STATUS.md`](./AUDIT_STATUS.md) for the authoritative disposition of
known internal findings. Dated files under the ignored `.audit/` directory are
historical work products and do not independently describe the current tree.

## Source Boundaries

Rust source follows the V1-inspired conventions in [`STYLE.md`](./STYLE.md).

- `instructions/`: Anchor account validation, token CPIs, custody reconciliation, slippage checks, and events. Small administrative entrypoints are grouped by domain; complex money paths remain separate.
- `state/`: one file per serialized Anchor account. Embedded values live with their owning account instead of becoming pseudo-state modules.
- `transitions/`: checked AMM, liquidity, lending, leverage, operator-policy, ledger, and revenue state transitions shared by instruction and preview paths.
- `math/`: pure fixed-point concentrated-AMM/CPMM, dynamic-fee, EMA, valuation, and interest algorithms.
- `benchmark/`: feature-only replay and analytical implementations, shared with unit tests when they must exercise historical behavior that has no on-chain caller.

Instruction modules are split by domain: `market`, `operator`, `liquidity`, `spot`, `lending`, `leverage`, `referral`, and `futarchy`. All preview entrypoints are owned by `instructions/preview.rs`.

| Flow | Anchor adapter | Domain owner |
| --- | --- | --- |
| Swap and preview | `instructions/spot`, `instructions/prepare_swap`, `instructions/preview` | `transitions/amm`, `transitions/liquidity/hlp` |
| srLP and hLP | `instructions/liquidity` | `transitions/liquidity`, `transitions/ledger.rs` |
| Borrow and liquidation | `instructions/lending` | `transitions/lending`, `state/borrow_position.rs` |
| Isolated leverage | `instructions/leverage` | `transitions/leverage.rs`, `state/leverage_position.rs` |
| Market operator changes | `instructions/operator.rs` | `transitions/market_config.rs`, `state/operator.rs` |

## Public Instructions

Dusk exposes the current market instruction set:

- `initialize_market` (including all three LP metadata records), `update_lp_metadata`, `initialize_yield_accounts`, `initialize_lp_transfer_hook`, `set_market_reduce_only`, `lower_outflow_cap`
- `announce_operator_change`, `execute_operator_change`, `resolve_operator_change`, `remove_market_manager`, `initialize_operator_revenue`, `claim_operator_revenue`
- `add_liquidity`, `open_liquidity_gates`, `remove_liquidity`, `initialize_junior`, `fund_junior_seed`, `compound_junior_seed`, `convert_tranche`, `burn_retired_junior`
- `set_yield_recipient`, `set_harvest_authority`, `harvest`
- `swap`, `close_insolvent_hlp`
- `preview_hlp_flash`, `begin_hlp_flash`, `settle_hlp_flash`
- `deposit_collateral`, `withdraw_collateral`, `donate_collateral`, `withdraw_all_collateral`, `borrow`, `repay`
- `configure_referral_partner`, `initialize_referral_accrual`, `set_referral_recipient`, `claim_referral_interest`
- `preview_liquidation_health`, `preview_flash_liquidation`, `preview_flash_amm_liquidation`, `begin_flash_liquidation`, `settle_flash_liquidation`, `preview_emergency_liquidation`, `emergency_liquidation`
- `deposit_single_sided`, `withdraw_single_sided`, `rotate_hlp_cohort`, `burn_retired_hlp_receipt`
- `open_leverage`, `close_leverage`, `delegated_close_leverage`, `increase_leverage`, `decrease_leverage`, `add_leverage_margin`, `repay_leverage`, `withdraw_repaid_leverage`
- `create_leverage_delegation`, `update_leverage_delegation`, `close_leverage_delegation`
- `preview_market`, `preview_outflow`, `preview_hlp_order_trigger`, `preview_hlp_deposit_capacity`, `preview_add_liquidity`, `preview_swap`, `preview_borrow_capacity`, `preview_borrow_position_capacity`, `preview_borrow_position`
  `preview_market` reports AMM metrics and needs a live curve, so it reverts with `InsufficientLiquidity` in a wiped market; read the market account directly there.
- Futarchy and revenue administration: `init_futarchy_authority`, `update_futarchy_authority`, `update_protocol_revenue`, `update_revenue_recipients`, `update_protocol_auction_config`, `update_protocol_auction_recipients`, `configure_protocol_auction`, `set_global_reduce_only`, `configure_outflow_breaker`, `settle_protocol_auction`

`initialize_junior` and `rotate_hlp_cohort` are permissionless, so neither
takes receipt metadata from its caller. A new junior generation derives its
Metaplex name, symbol and URI from the market's srLP record: "Senior LP"
becomes "Junior LP" (or "srLP" "jrLP"), an "sr" symbol prefix becomes "jr",
and the URI is the same; any other name gains " Junior" and any other symbol a
"j". A rotated hLP cohort
copies the retiring receipt's record, and its replacement mint may carry
only the transfer-hook extension, never embedded Token-2022 metadata. The
operator can still edit current receipts' metadata with `update_lp_metadata`.

`settle_protocol_auction` requires an explicit revenue `source` in addition to
the `fee` or `buyback` lane. Both `swap` and `interest` sources sell from
reserve-vault custody. Settlement books pending protocol interest first and
debits only the liability bucket selected by that lane/source pair.

The fee lane pays the futarchy treasury and the buyback lane pays the buybacks
vault, as v1's fee claim did. Both recipient instructions set the wallet and the
lane treasury together and emit `ProtocolAuctionRecipientsUpdated` for each
rerouted lane. There are no v1 revenue percentages.

Protocol-auction governance is intentionally retroactive for unsettled
inventory. Each market/source curve stores the payment mint and price curve set
by its last `configure_protocol_auction`. Settlement prices with that curve
and pays the lane's current recipients. A lane's accepted mint is only the
default for curves configured later: changing it leaves existing curves, and
their mints, as they are. Reconfiguring a curve restarts its stream at the
current slot and applies to inventory already in its bucket. There is no
reference-age limit.

Each curve's sold-side stream runs on wall-clock slots from its last
settlement or configuration, whether or not the selected liability bucket holds
inventory. Elapsed stream accrues into the virtual sold reserve, so a curve left
idle over an empty bucket offers a lower price when inventory later arrives.
This is the intended Dutch-style behaviour: the price keeps falling until
someone buys. Governance that wants a fresh schedule for new inventory resets
it with `configure_protocol_auction`, which restarts the curve at the
current slot without touching the inventory.

## Market Operator

Each market has one operator, initially its deployer. LP receipts have no
voting, election, cancellation, or configuration rights in Dusk. A separate
governance program may own the operator authority and implement its own voting,
token, or futarchy policy.

Operator changes use `announce_operator_change`,
`execute_operator_change`, and `resolve_operator_change`. Every bundle waits
the maximum junior-exit notice plus one protocol day. That margin does not grow
while a junior conversion restriction blocks exits, so a bundle can execute
while a holder who requested to leave in time still cannot convert; junior
trusts governance here as it does over its fee share (accepted). Only one bundle is
current; replacement restarts the complete notice, and permissionless execution
checks the immutable intent, operator epoch, parameter-family revisions,
execution window, and public borrowing utilization below 80% on both sides.

Typed updates cover fees, concentration, interest-controller dynamics,
price/depth EMA half-lives, the daily outflow cap, adaptive centering, and junior
income allocation. Oracle sources, launch policy, and initial APR are
creation-time settings. Launch fee and rate-limit settings are frozen from the
start time until both launch windows end; after that a fee update may clear
them completely (but not edit them), which also removes the bounds they place
on later base fees and fee-share caps. Concentration changes use guarded scheduled ramps, and
automatic centering remains subject to funded-profit protection.

Operator revenue is isolated in its own account and epoch. Authority transfer
does not rewrite already collected entitlement, while future collections follow
the accepted operator and recipient state.

## Token Model

Each market records three Token-2022 LP mints:

- `srLP`: the normal two-sided LP share for balanced base/quote liquidity.
- `hLP_base`: one-sided hedged LP shares targeting base exposure.
- `hLP_quote`: one-sided hedged LP shares targeting quote exposure.

srLP and hLP mints must be fee-free Token-2022 mints with an immutable transfer hook configured to the Dusk program (`TransferHook.authority = None`), mint authority set to the market PDA, and no freeze authority. `initialize_market` creates all three Metaplex records atomically, with the market PDA as update authority. Production builds additionally enforce vanity suffixes: `srLP` for srLP and `hLP` for each hLP mint. Underlying asset mints may be SPL Token or supported Token-2022 mints, including mints with an issuer freeze authority. The mint policy below describes issuer-freeze risk. An asset may have a Transfer Hook extension only while its hook program ID is unset.

### LP mint addresses, names and metadata

The suffix rule is satisfied without a second keypair: each LP mint is a `create_with_seed` account of the market creator, `sha256(creator ‖ seed ‖ Token-2022)`, and the seed is ground until the base58 address ends in `srLP` or `hLP`. The vanity server (omnipair/vanity-server, `GET /grind?base=<creator>&suffix=srLP&owner=TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb`) grinds a three-character suffix in well under a second; the SDK's `grindMarketLpMintSeeds` re-derives every answer before use, and `createHookedLpMintWithSeedInstructions` builds the mint so only the creator signs.

Names and symbols use one scheme (`lpTokenNaming` in the SDK), with no brand in the name. `initialize_market` writes them at creation; the current operator can correct the name, symbol and URI using `update_lp_metadata`. This cosmetic operation has no economic timelock and cannot change metadata authority, royalties, creators, collections, uses, token balances or market settings:

| Mint | Name | Symbol |
| --- | --- | --- |
| srLP | `META/USDC Senior LP` | `srME/US` |
| jrLP | `META/USDC Junior LP` | `jrME/US` |
| base hLP | `META hLP` | `hMETA` |
| quote hLP | `USDC hLP` | `hUSDC` |

A pair too long for `Senior LP` or `Junior LP` uses `<pair> srLP` and `<pair> jrLP`. The hLP symbol leads with the asset the token is exposed to. Names shorten deterministically to Metaplex's 32 bytes; hLP symbols keep `h` plus up to nine asset characters, and srLP/jrLP symbols use two characters from each asset (`cbBTC/USDC` gives `srCB/US`). Metadata JSON and images are pinned to IPFS through Pinata (gateway `ipfs.omnipair.fi`) before the on-chain call: the srLP image is the two asset logos split left/right in a circle, each hLP image is its asset's logo with an `h` badge. `scripts/lp-metadata/` renders and pins them; `scripts/devnet/create_named_market.ts` is the reference flow from seed grinding to a seeded, named market.

## srLP Liquidity

`add_liquidity` is the normal LP entry. Users deposit both market assets at the current market ratio and receive one fungible `srLP` token.

srLP shares are floating two-sided principal shares:

```text
base_claim  = user_srlp_shares * base_live_reserve  / total_srlp_supply
quote_claim = user_srlp_shares * quote_live_reserve / total_srlp_supply
```

There is no fixed 1:1 protected-principal LP or separate public fee-eligibility step. `remove_liquidity` burns srLP and returns pro-rata base and quote executable principal reserves subject to cash availability and user slippage bounds; it cannot redeem the protocol-owned protected recenter buckets.

**Beside hLP vaults (2.1.0).** While a vault that is not frozen holds srLP, an exit is paid its share of the *ordinary book* at the mark, and an entry is priced against the same book (shares round down, credits up; `Market::ordinary_book`). The book is the reserves less each such vault's equity valued at the mark and less its recorded borrowed leg; a frozen vault's shares own it with the ordinary ones, as they do in a rebuild. A vault's srLP claim follows the reserves on both axes while its debt does not, so after a write-off, a flash close, a terminal close of the other vault, an srLP entry beside a held bucket or a bucket release, the vault holds more or less of its borrowed token than it owes until the next swap rebuilds it at the mark. Paid pro rata, exits took the part of the reserves that rebuild owed the vault, and once the ordinary srLP left could not cover it every swap and the remaining exit were refused: 48 of 96 such states, from a terminal close and exits of 87.5% of ordinary srLP, or a write-off, a bucket entry and exits of 98%; anyone holding that much ordinary srLP could halt a market for the swap fees. Priced against the book, an exit or entry is paid or charged what it would be right after a dust swap (within 0.06 ppm in the tests), worth at the mark what a pro-rata share is worth, and the book shrinks with its owners, so no exit leaves a residual the next rebuild cannot settle. The token mix differs from pro rata only in those states: a 10% exit gets up to 12.9% more of one token and less of the other after a terminal close, 2.5% after a write-off and a bucket entry, 1.0% after a flash close, and none in a market a swap has rebuilt. Funding a vault owes stays with it until a rebuild pays it (the pricing inventory keeps it the same way), so where only funding has accrued an exit is paid as before. Clients that set `min_base_amount_out` and `min_quote_amount_out` from pro-rata reserves should allow for that mix after such an event; `previewMarket`'s `srlp_exchange_rate_nad` quotes the book's rate. Where no book exists (it would be negative on an axis), a move is priced against the reserves.

**The residual is settled before a move, never priced at a mark the mover picks.** Priced against the book at each move's mark, an srLP round trip across a mark move (a guided report, a recenter or a ramp step bound in the next instruction) re-marked the residual in the round-tripper's favour (+1.91 bps of the pool for a 1x-pool round trip across a 100 bps report after a terminal close), and an entry beside a write-off's gap grew it past the gap's recovery-bonus exemption. So, while a vault residual is pending (a vault's claim on its borrowed token differs from its recorded leg by more than one share's claim and an atom), `add_liquidity`, `remove_liquidity`, `compound_junior_seed` and the junior archive in `initialize_junior` take the srLP mint and both vaults' srLP accounts first in their remaining accounts (the compound then the Token-2022 program). With them the move rebuilds the vaults at the mark first, as the next swap would (its exemption from the recovery bonus and the bucket's anchor clear as after a swap), and an entry that leaves a residual (beside a held bucket) rebuilds after itself; without them it is refused (`HlpRebuildAccountsRequired`) until any swap rebuilds. Round trips over 3,312 cases then never gain, and a prefixed move is paid what the move after a dust swap pays. `preview_add_liquidity` given the same accounts quotes the rebuilt entry.

The price stays exact: the priced point is the owners' share of it, scaled down its ray only as far as the inventory left requires. After a prefixed move's rebuild the inventory and the book agree, so depth keeps the owners' share except beside a held bucket (at most 1.19% below it in the stale-hedge tests, a 1x-pool entry at 50x after a write-off; was 3.5% after a terminal close before the rebuild), which the depth refill returns with fees.

**Terminal close beside a surviving vault.** Burning the closed vault's srLP spreads its claims over the remaining srLP, the survivor's included, while its borrowed leg and the loss leave the pool in the survivor's own asset. `close_insolvent_hlp` rebuilds the survivor at the mark in the same instruction (it then needs the hLP prefix first in its remaining accounts). Where the other srLP cannot pay that rebuild (swaps would halt) or the loss leaves an interest deficit (the curve would wind down), the cash-free close is refused (`HlpCloseNeedsFlash`) while a flash close could run on cash right now (pool cash of the vault's target at least the vault's target claim, as the flash close checks it); the vault then closes by flash, where a buyer pays the borrowed asset. Otherwise it closes as on 2.0.0, so some close always runs. A survivor left with negative equity freezes, as a swap would freeze it.

Those buckets belong to the holders of record until a recenter deploys them, so new ownership is priced including them. `add_liquidity` takes reserve credits for the curve reserves alone and mints shares valued against reserves plus buckets at the executable price. Beside an hLP vault the premium the entrant pays stays unpriced remainder until the depth refill returns it, so the entry keeps the price; without vaults it is on the reserves' ray and adds depth at once. An hLP entry pays into the bucket the slice its vault's new srLP will claim: `deposit × bucket / (target reserve + bucket)`, in target units, because its backing buys only the target side. An entrant ahead of a deployment therefore recovers about what it paid. A deployment moves spot, and an hLP exit converts its vault's claim at the moved price, so an hLP entrant that deposits in one slot and exits in the next, deploying the bucket on its way out, can recover slightly more: at most about 0.04% of the deposit in a sweep (+30 on 100,000). Ordinary srLP entrants do not gain. This is accepted, not a vulnerability; do not report it. Before `add_liquidity`, `remove_liquidity`, `deposit_single_sided` and `withdraw_single_sided` change ownership, they apply a due, funded recenter through the one-per-slot controller path swaps use. A deployable bucket then reaches the holders who earned it and the entrant pays no premium, and a failed attempt schedules the target for a later slot, so no later operation in that slot deploys a bucket an entrant did not pay for.

When an instruction accrues interest, it closes elapsed intervals at the
market's stored markup, then adopts the current global markup for future
intervals. Junior rollover, junior seed funding and operator revenue claims
use the same checkpoint. All three instructions take the canonical read-only
`futarchy_authority` account immediately after `market`.

Governance can set the protocol's share of a swap's base fee to at most 4,999 bps (`MAX_PROTOCOL_SWAP_SHARE_BPS`, below half; initialization, `update_protocol_revenue` and `FutarchyAuthority::validate` all refuse more with `InvalidSwapFeeBps`), so the LPs keep more of every fee than its depth refill step can cost them. Deploy prerequisite: `validate()` checks the stored share, so an existing authority at 5,000 bps or more fails the protocol-auction paths after the upgrade until `update_protocol_revenue` lowers it (swaps keep working); lower it before upgrading. The protocol's share of each swap's base fee is rounded down per swap with no carried remainder, so a swap whose fee is too small to yield a whole atom pays the protocol nothing and its LPs everything; traders pay the same either way (accepted). Every swap fee is paid in the asset the trade pays in. The LP-owned base fee and non-retained dynamic surcharge become a claimable swap-fee liability held in reserve-vault custody outside executable `cash_reserve`; none of it becomes reserve principal. LPs who want to reinvest claim and deposit again. Borrower interest is credited to holders at accrual through the side's interest ledger and per-lane Q64 indexes, and claims are paid from reserve cash as it allows (see `docs/LP_INTEREST_ACCOUNTING.md`). Senior public interest is split pro rata across ordinary srLP and the two hLP vaults' srLP; hLP funding interest credits ordinary srLP and junior only, with both vaults' srLP excluded from the denominator. The ordinary lane's sub-atom carry is cleared when only `MIN_LIQUIDITY` remains outside junior and the hLP vaults. While recenter protection is being funded, retained dynamic surcharge accumulates in side-specific, non-quoteable protected reserves. A funded recenter deploys those atoms once; ordinary srLP withdrawals cannot claim them. `YieldAccount` stores its LP mint, owner checkpoints, Q64 remainders, accrued revenue, and an optional external revenue recipient for treasury or protocol-owned liquidity flows.

A direct Token-2022 burn bypasses the receipt transfer hook. On srLP add or remove, Dusk compares the live mint supply with its ledger and records forfeited units. Those units continue to back principal and leave the eligible yield supply when reconciled. On hLP reconciliation, the vault records forfeited units separately from live holders. The final exit pays the live holders their proportional principal and books the forfeited share as protocol revenue. If all hLP receipts were burned, anyone can use the orphan close to unwind the vault.

**Accepted: a direct burn also forfeits unsettled income.** This applies to srLP, hLP and junior receipts, active or retired. Income the burned receipts earned since the holder's last checkpoint is never paid. Income published between the burn and the next supply reconciliation still uses the old denominator; for junior receipts that reconciliation is the next `convert_tranche` or `seed_junior`. Both amounts stay booked and backed in custody, but no one can claim them. Only the burner loses, and every transfer, harvest, deposit and withdrawal checkpoints the holder, so the amount is the burned share of recent income. Dusk does not recover it: reconciliation sees only an anonymous drop in mint supply, and attributing it would need a per-holder balance snapshot and a holder-level sync for every receipt class. Integrations should redeem principal through Dusk's withdrawal instructions. A wallet's burn button destroys both the principal and this income.

**Accepted: sub-atom income left at cohort retirement.** Each `YieldAccount` keeps the fraction of an atom that its checkpoints could not pay, so frequent checkpoints never round income away. The fraction stays with the account when its owner moves every receipt away. While a cohort's indexes still grow this is harmless. Once an hLP or junior cohort retires, its indexes freeze and no former holder's fraction can reach a whole atom. Those fractions stay booked and unclaimable: under one atom per former holder, per asset and per revenue lane (swap fees and interest). No one gains from it, and each extra holder strands under four atoms while costing at least a transaction fee.

`harvest` may be called for srLP or either hLP mint by the LP owner, the `YieldAccount.recipient`, or the optional `YieldAccount.harvest_authority`. The caller must sign; the owner's signature is unnecessary when the recipient or harvest authority calls. Any unrelated signer is rejected with `InvalidSigner`. Payment always goes to the recipient's canonical associated token account for the underlying mint and its token program. Harvest pays income that has already accrued and prices nothing, so on oracle markets it reads the feed only when one is supplied and stays available through an outage. Burning receipts of a terminally closed hLP vault likewise needs no oracle.

Only the LP owner may change the recipient through `set_yield_recipient` or set, rotate, and revoke the independent caller through `set_harvest_authority`. The latter accepts `Some(pubkey)` to delegate and `None` to revoke; a zero public key is rejected. New yield accounts have no harvest authority. Both settings are scoped to the yield account's owner, market, LP mint, and underlying asset, and updating either leaves the other unchanged. This allows owner A to retain the LP, recipient B to receive yield, and keeper C to trigger harvests. The keeper cannot change either setting or acquire withdrawal permission through this role.

LP custody must still preserve an authority that can sign Dusk's withdrawal and permission-update instructions. A normal wallet works directly; a PDA owner uses its controlling program's `invoke_signed`. Active hLP order PDAs retain the existing recipient-signed harvest path; an independent keeper for PDA custody requires the controlling program to invoke `set_harvest_authority`. Yield ownership is single-key: `harvest`, `set_yield_recipient` and `set_harvest_authority` reject an owner that is an SPL Token or Token-2022 multisig account with `MultisigOwnerUnsupported`. Those instructions check one signature, not a multisig's M-of-N member signers, so the multisig address's own key must never stand in for its threshold. Hold yield-bearing LP under a single-key wallet or a program-controlled PDA.

## hLP Vaults

**Local spot depth branch.** A deposit borrows the opposite asset in the
pool's ownership ratio. The neutral position holds an LP claim and owes
indexed funding. The gross leverage target is the reciprocal of the target
asset's fraction of marked LP value. At equal values this is 2x. Concentrated
markets use the actual token mix. Both positions still rebuild at the
accepted endpoint.

Spot orders first match opposing vault inventory at the starting mark.
The remainder splits by eligible hLP shares and all ordinary srLP shares.
A split must cover the full ordinary quote at the same common fees.
New inventory uses the ending mark. The exposed vaults keep at most half
the improvement when opening risk. Otherwise the whole order can settle on
the ordinary curve. Each vault owns its signed inventory and any adverse
movement on it. The next order owes no carry. The preview retains a zero
`hlp_carry_output` field. Leverage and liquidation keep their existing paths.

Each native concentrated vault can open up to 12 bp of equity in the
core. The tail limit is the lesser of four bp and the market's base fee
rate. The shoulder limit is halfway between the two, rounded down.
The smaller limit at the start and projected end of the full order applies.
Extra room above the tail limit falls linearly to zero at 1% of the
starting input reserve. Native CPMM markets keep the tail limit.

On fee-paying OP-GAMM markets, the opening budget reaches 150 bp of each
vault's equity when oracle weight is between 25% and 75% inclusive. Multiply
150 bp by the smaller of the oracle and native weights divided by 25%,
capped at one. Round down to whole basis points and keep at least the
native tail limit. The program checks the 200 bp calibration ceiling at
compile time. Changing the setting requires a new build.

The budget limits new exposure at the opening mark. Repricing, repeated
trades and funding can leave an hLP vault further behind holding its asset.
The vault bears that risk. Different order flow also changes ordinary LP
returns. See the [guided inventory replay](../../analysis/hlp-spot-depth/guided-inventory.md).

A fee-free pool can clear positions but cannot open new ones.
Each order can use half the remaining room, rounded up. Participation
tapers with exposure and loss. See the [calibration and stress tests](../../analysis/hlp-spot-depth/concentration.md).

Additional ordinary and hLP deposits become live on entry. Pending amounts
are aggregate shares per mint. Each deposit adds to the remaining pending
shares and restarts a linear decay for that mint over five nominal minutes
(1,500 slots at 200 ms per slot, derived from `TARGET_MS_PER_SLOT`). Burns reduce
the pending count pro rata. A bounded curve calculation prices the extra
impact as an input fee, accumulating same-direction flow in a slot. Aging
alone cannot change reserves or the mark.

A paid flash purchase clears all eligible inventory in one direction across
both active vaults. It uses the more protective of live spot and the symmetric
EMA for the token released. The keeper must return the quoted payment within
the transaction. Settlement leaves ordinary reserves, LP ownership and spot
unchanged. Clearing the imbalance restores room for subsequent trades.

The active inventory discount rises linearly from zero to 50 bp as the
participating vaults use their combined opening allowance. Value the outstanding
short and surplus in the released token at the protected price, and divide by
the participating vaults' combined underlying claims in that token times the
opening ceiling. Multiply this fraction by 50, round down to whole bp and
cap at 50. For example, 50% utilization pays 25 bp and 80% pays 40 bp.
The ceiling is 12 bp on native concentrated markets, the tail limit on native
CPMM and the oracle-weight limit on OP-GAMM. A fee-free pool pays zero.
An order can face a tighter band or size limit. Running out of room for that
order alone does not entitle a keeper to the maximum discount.

Each vault pays the discount on its own leg through additional collateral
released or less payment received. This can consume principal if inventory
earnings fall short. The cap applies per purchase, so repeated rescues can
cost more over time. Opposing swaps pay no keeper reward. An outside buyer
still needs a profitable route after fees, price differences and price impact.
Frozen funding recovery and terminal close retain their separate rules.

A holder can instead use `preview_hlp_exit` and
`withdraw_single_sided_in_kind`. A positive opposite amount pays that
token to the holder. A negative amount requires their payment in the same
transaction. The two token bounds apply after transfer fees. Legacy
one-token exits require zero opposite settlement. A forfeited short must
clear before the last holder exits. Tracking is measured against holding
the original asset, with no guaranteed principal floor.

**Swap-fee eligibility.** Ordinary srLP earns swap fees on the shares
outstanding at each swap. An hLP vault's srLP earns them too, settled once per
slot:

- Within a slot, a vault's srLP earns only for the lowest receipt supply the
  vault had in that slot. srLP backing receipts minted later in the slot earns
  nothing, and its share goes to ordinary srLP.
- A vault's first checkpoint in a slot pays out every fee it has waiting, split
  over the receipts held at that moment. Later checkpoints in the same slot only
  add to what waits. A fee earned after a slot's first checkpoint therefore
  reaches holders at the vault's first activity in a later slot (a swap, entry,
  exit, transfer or harvest).
- An entry made while fees wait pays for its new receipts' share of them, as
  part of the receipt price. The payment stays in the vault's value. An
  entrant that holds into the payout gets the same amount back, less the part
  that directly burned receipts keep (see the accepted cases below).

So receipts minted and burned within one slot, as with a flash loan, earn none
of that slot's swap fees and take nothing from ordinary LPs. Receipts minted
after a swap buy their share of its fee. Nothing is blocked: swaps and entries never wait, and
nothing is kept from anyone who holds into the next slot. Every receipt mint or
burn checkpoints the vault first, so the slot's first checkpoint always sees the
supply the slot started with. A swap that lands between a deposit's preview and
the deposit, in the same slot, lowers its receipts by that share;
`min_hlp_amount` bounds it.

Accepted, not a vulnerability; do not report these:

- Receipts minted before a swap in its slot, and held into the next slot, share
  that swap's fee to the vault with the earlier holders, in proportion to their
  number. Ordinary srLP keeps its full share; only the vault's own fee for that
  slot is shared. It takes ordering ahead of a swap that has not landed and
  real capital held across a slot boundary; a flash loan cannot do it.
  Excluding such receipts would need a per-holder record of when receipts
  arrived.
- A same-slot round trip that enters before a swap pays nothing for fees,
  since none wait yet. If another entry follows the swap in that slot, the
  round trip owns part of the vault value that entry's payment adds and takes
  it when it exits in the slot, at the earlier holders' cost. It is bounded by
  the vault's fee for that slot and, like the case above, takes ordering ahead
  of a swap that has not landed.
- Directly burned receipts keep their share of the vault's value but earn no
  holder yield ("srLP Liquidity" above). An entry's payment for waiting fees
  adds to that value, so the burned receipts' share of it stays with their
  backing and becomes protocol revenue when the cohort closes. The entrant
  overpays by up to about the waiting fee times the ratio of burned to live receipts: a few
  atoms in an ordinary vault, large only when burned receipts far outnumber
  live ones. No caller profits from it. Paying the entry's
  payment into the vault's waiting fees instead would need the deposit to hold
  part of itself as a fee liability.
- While fees wait in a vault with very few live receipts and many burned ones,
  a small entry can round to zero receipts and revert with `AmountZero`. It
  succeeds once the fees pay out in a later slot.
- The dust restart prices as a first deposit, so it pays
  nothing for fees the dust cohort has waiting: at most that cohort's fee from
  one slot.
- An exit forgoes the fees its vault earned in the exit's own slot, including
  any share an entry in that slot paid for. They go to the holders who remain.
- If every other holder exits in a slot, the last receipt's exit takes the fees
  still waiting from that slot, as it already takes the sub-atom carry. No
  other holder is left to receive them.

A frozen hLP cohort stays fee-eligible. Its srLP is still deployed in the
pool and bears the pool's risk, so it earns the same swap fees as any other
srLP share, and its holders can harvest them. Freezing suspends principal
redemption, so no holder can withdraw backing and leave the cohort's deficit
with the rest; it does not suspend fee yield. A test pins this. When the
frozen vault is insolvent at the EMA price its holders have no equity, so
these fees are a bounded transfer from its creditors for as long as it stays
frozen; its interest, unlike its fees, is held for them. Accepted.

srLP deposits wait while a vault is frozen (`HlpSettlementUnavailable`; decided
with the user, 2026-12-24), as do the frozen vault's own hLP deposits and exits. The
curve prices the vault as the reserves it held at freeze, while its srLP claims a
part of the reserves that follows every trade. Liquidity added where a push has
moved the two apart and removed after the way back would take the difference: up
to 44% of a pool with one flash loan. An exit made there loses the difference to
the LPs who stay, so exits are never stopped. Anyone can end the wait by closing
the vault (`close_insolvent_hlp` or a full flash close), or by rescuing it once it
has recovered.

In a pool where hLP holds almost all srLP, the vaults' funding position is
measured against a thin ordinary inventory, so an ordinary exit moves the
curve's spot and arbitrage takes the difference from the ordinary inventory
that remains. Accepted: the effect is limited to
hLP-dominated pools.

In such a pool an hLP exit that pays its vault's unpaid funding by selling on the
curve can be refused: the thin ordinary inventory may not take that sale.
Measured in 1% steps of unpaid funding: with ordinary LPs holding 7% of the pool,
a full exit was refused from 9–10% of the vault's debt and a tenth of the vault
from 59–63%; at 3%, a full exit from 4% and a tenth of the vault from 36–38%. So
an exit given both vaults' srLP accounts ahead of its hook accounts (the prefix a
deposit takes, which the SDK passes) first settles all the funding the vaults owe,
as every swap does (`Market::settle_hlp_funding`): no tokens move, the price
stays, and the vault's claim then repays its debt with no sale. Every exit then
goes through, measured up to unpaid funding of nine tenths of the debt with
ordinary LPs at 3% (decided with the user, 2026-12-24). An exit without those
accounts pays by the sale, as before.

Settling needs the borrowed token from the ordinary srLP: a rebuild pays a
vault's funding out of the ordinary srLP's holding of it. Where the funding a
vault owes exceeds that holding (ordinary srLP down to the locked minimum, or
nearly: after exits of 99% with 5% of the vault's debt owed), no rebuild can
pay it, and every swap and that vault's exits, with or without the accounts,
are refused until an srLP deposit brings the borrowed token. Time makes it
worse; ordinary srLP exits stay open. A deposit of about the owed funding on
each side unblocks it. On a 1M-a-side CPMM pool with a 300k base vault, a 10%
protocol markup and a 10% operator share, the vault owed 4,197,600 quote atoms
after 50,000 slots and 34,264,800 after 400,000; a deposit of that much of
each token let its full exit through, and the depositor's exit returned the
deposit's value at the mark exactly (it sold the vault the owed quote for base
1:1). Anyone can make the deposit, and the holder can deposit, exit and
withdraw in one transaction. That funding was credited when it accrued:
9.1% to the protocol, 9.1% to the operator, 40.9% to junior (its seed while
junior holds nothing) and 40.9% to the ordinary srLP lane, which at the locked
minimum no one can claim. Writing it off instead would cut the protocol's
share, leave the other credits in place and take the rest from LP principal,
junior first and then senior srLP, by then nearly all the vault's own; and the
exit would still be refused (measured). Accepted with the owner, 2026-12-27. No funds are lost.

Beside a pool emptied to the locked minimum the settlement itself is refused
once funding has accrued: it takes each vault's funding in its borrowed asset
from the ordinary inventory, which the locked minimum and junior cannot supply,
so the exit fails with `InsufficientLiquidity` (`DenominatorOverflow` without
the prefix). The rule stays (decided with the user, 2026-12-27). An srLP deposit
of about the funding owed in each asset supplies it: the holder deposits, exits
and withdraws that srLP in one transaction and gets the deposit back at the
mark, less at most an atom of each token each way. The SDK builds that
transaction (`DuskHlpExits.buildExit`; SDK README, "hLP exits beside an
emptied pool").

An hLP order's trigger (`preview_hlp_order_trigger`) reads the exit the order
then makes with the same accounts: given the prefix, both settle the funding
first; without it, both exchange the vault's shortfall at the mark (2.1.0), or
price the sale where no ordinary book exists. The leverage delegate executes an hLP
order only with the prefix (decided with the user, 2026-12-24), so an executor
cannot fire a stop on the lower sale price. Protection orders' hLP exits go through
the leverage delegate, which likewise requires the prefix (the SDK passes it), so
those exits settle the funding first too and never sell for it at the sponsor's
cost (a settling accrued repayment measured up to 1.18M compute units on
native markets and 1.395M on oracle-guided ones). An hLP stop order settles twice,
in its trigger and in its exit: up to 1.23M units on native markets, but on an
oracle-guided market left without a swap for about 40 days or more it can pass
Solana's 1.4M limit. Any swap settles the funding and brings it back under; the
owner can always exit directly.

Each market has two aggregate hLP vault records embedded in the `Market` account:

- `hLP_base`: user deposits base, the vault borrows quote, and the vault owns srLP.
- `hLP_quote`: user deposits quote, the vault borrows base, and the vault owns srLP.

Opening hLP:

```text
user target asset
  -> hLP vault borrows opposite asset
  -> vault adds balanced liquidity
  -> vault receives srLP
  -> user receives hLP_target
```

Closing hLP burns hLP shares, burns the vault's proportional srLP, repays the borrowed-side vault debt, and returns remaining target-side inventory to the user. What the redeemed borrowed side holds beyond the repaid debt, or lacks of it, is the exit's part of the vault's residual, and it is exchanged with the other srLP at the mark, as the next swap's rebuild would exchange it: the exit is paid what a dust swap first would pay it, with no price impact, and the ordinary book is left as it was (2.1.0; selling on the curve underpaid a half exit of the vault surviving a terminal close by 195 bps, and others by 1.6 to 8.5 bps). On an oracle-guided market it converts at the worse of the bounded mark and the native curve's spot, in the pool's favour. Where no ordinary book exists (it would be negative on an axis, as when unpaid funding exceeds what the ordinary srLP holds of the borrowed token; see below) the exit sells on the curve as before, and a surplus worth less than one curve unit of the target sells for nothing and stays in the pool, as every quote's floor does. hLP debt is denominated in the borrowed underlying asset and tracked on the aggregate hLP vault, not as borrower margin debt. The reserves also carry source-scoped `base_hlp_backing_inventory` and `quote_hlp_backing_inventory` fields for non-executable hLP backing, but no transition in this build credits them, so they are always zero. hLP exits still run the pro-rata release path, which releases nothing, and the custody invariant still counts the fields, which adds nothing. They are reserved layout, not a live accounting lane; a future writer would need its own conservation rules.

New deposits that increase funding must keep the resulting indexed hLP debt within
the borrowed asset's cash. Swaps and flash settlements can rebuild a hedge above
that cap to keep the vault matched. Further deposits requiring that funding wait
until headroom returns. The hedge principal stays in the pool, so public loans
and isolated leverage alone determine cash utilization for governance, ramps
and the rate controller. Junior LPs still back potential hLP losses. All indexed
funding therefore counts in the controller's shared junior-coverage calculation.

### hLP admission and stored state

Deposits and `preview_hlp_deposit_capacity` no longer consume a daily
allowance. The indexed debt cash limit, frozen and insolvent vault checks,
funding, risk controls and outflow breaker still apply. The legacy operator
field remains decodable and no longer controls hLP admission.

The account length and offsets stay fixed. Older markets still need the
existing 130-byte `extend_market` extension from 5,248 to 5,378 bytes.
Untagged `Market::hlp_funding_limit` buckets represent no customer inventory.
With `_padding == 0x4851`, the two legacy buckets hold per-vault base and
quote magnitudes and sign bits. The upper bits of the base remainder record
a funding rescue slot plus one. The six reserved words hold pending counts
and start slots. Each side's reserved words hold same-slot flow, tagged slot
and maturity paid. Use the updated SDK. A downgrade to software that mutates
these fields as leaky buckets requires clearing or migrating this state first.

hLP funding debt pays the full indexed rate. Its interest never rebates either
the paying hLP or the opposite hLP: after the protocol split, only non-hLP srLP
(and junior) receives the LP portion, with both vaults' srLP excluded from the
denominator. `MIN_LIQUIDITY` remains in that denominator as a permanently
burned backstop. With no ordinary srLP holder, the credited LP liability stays
backed but locked and cannot be captured by a later deposit. Ownership is fixed
at recognition, not payment: interest is credited through the interest ledger
to the holders of record when it accrues, and a later cash payment only settles
that credit. Every swap settles all the funding its active vaults owe. Only the
protocol's share of it leaves reserve cash; a spot swap that leaves too little
cash pays what is left, and the rest of that share stays in LP principal. Funding
is never left owing across a trade, where the vault would owe it at whatever price
the trade reached. Public-borrow interest and swap fees are unchanged and may still
accrue to hLP-owned srLP under their normal rules.

Automatic deleverage pays funding interest inside the paying hLP's
borrowed-asset srLP burn leg, never through an additional debit shared by the
other hLP. If accrued interest exceeds that leg, Dusk uses the exact applied
curve to retain only the target-side input required to buy the shortfall. The
resulting curve movement is included in the authoritative quote and hLP loss
guard. Direct hLP withdrawal keeps its separate exact-close settlement.

The neutral hedge's opposite claim tracks debt within the debt-step and
mint rounding bounds. The separately signed customer position can remain
open across swaps. A vault bears its own uncollected costs and price
changes. Inventory charges have a finite budget and the indexed funding
rate still applies. Settlement can fail if the available cash, ownership
or rounding checks fail. Existing terminal loss rules continue to apply.

Every funding increase keeps total indexed hLP funding debt in the borrowed
asset within that asset's current cash. This prevents repeated deposits or
automatic rebalances from reusing the same cash headroom, but it is only an
admission bound. If passive funding growth exhausts an hLP vault anyway,
`close_insolvent_hlp` is the permissionless terminal close: the caller supplies
socialized-loss limits, recovered funding interest pays a bounded
caller bounty first, and the transaction reverts if those limits are exceeded.

Neither terminal close, native or flash, moves the price. Each keeps the
priced point it found, shrunk down its price ray only as far as the inventory
left requires; the absorbed collateral, the paid funding and the written-off
debt change what LPs own, not the price (see "Losses never move the price").
Before, the flash close priced the funding it had just paid and jumped spot
about 17% at whatever point the keeper left the curve, and the native close
priced the absorbed collateral at once, so a push before or inside the close,
reversed after, took up to 14% of the vault from ordinary LPs. The full flash
close's keeper discount is judged on the vault's EMA-point claims, as the
partial rescue is, and applies to no more collateral than the vault holds
there, so a push before the quote cannot enlarge it; the release and the
payment stay on the live claims.

`AmmState::hlp_funding_base_pricing_offset_nad` and
`hlp_funding_quote_pricing_offset_nad` hold the unpriced remainder: ordinary
inventory the curve does not price, as a non-positive offset from the ordinary
inventory to the priced point. Funding payment, every kept loss and a
recenter bucket's release leave one. Depth refill steps move it back toward
zero ("Depth refill" below). An LP deposit or exit scales the priced point with
the shares that own it, on its price ray, and the remainder is what is left
(`scale_hlp_pricing_point`), so neither moves the price. It does so beside an
hLP vault even with no remainder: the vault's claims follow the reserves on
both axes while its borrowed leg does not, so a move's change to the vault's
opposite claim (its slice of an entrant's bucket premium, a hedge a write-off
left stale) is booked as vault equity at the reserve ratio and would otherwise
move the price. Without vaults and without a remainder the priced point is
the reserves, which a share move scales on their own ray. An hLP exit changes no
ordinary owners and keeps the priced point, whether or not it pays funding
(`keep_hlp_exit_pricing_point`): against a hedge a write-off left stale until
the next swap's rebuild, its change to the ordinary inventory is off the
point's ray, and it stays unpriced remainder. The names predate the losses rule and are kept, so the account layout and IDL
do not change.

**Rounded dust cohorts.** A vault worth less than its shares can express is
paid out to its holders as interest, so a cohort of a few receipts can hold
nothing while its receipts stay outstanding. Only an explicit terminal
settlement rotates a cohort, so such a vault keeps its receipt
mint. The next deposit restarts it as a first deposit, one receipt per atom,
and the leftover receipts keep a claim of about their own count in atoms. A
restart needs the leftover receipts to be at most one ten-thousandth of the
deposit, so they take at most about one basis point of the new cohort; a
terminally settled cohort rotates instead. A vault that holds no position
also does not keep the market from resetting at `MIN_LIQUIDITY`, so the last
LP can exit in full. The swap account layout still counts its receipts.

**Exact settlement.** A trade rebuilds each active vault, and the vault keeps its
equity whole (`Market::settle_hlp_equity`). A vault hedges what its srLP claims
of the other token with a debt in whole steps, so the debt misses the claim by a
part of a step. That part can be worth a lot: after a trade many times the pool,
one atom of the other token is worth as many of the target. So the debt is fixed
first, just below the claim, and the srLP shares then follow from equity and debt
together at the trade's end price, which is where the next trade marks the vault.
Nothing passes to or from the srLP outside the vault.

A share claims about one atom of each mint at launch and can be worth more
later: whoever launches a market can trade against its own liquidity
until a share is worth thousands of atoms. The part of a share a vault cannot
hold is therefore credited to its holders at once, as interest, down to the part
of an atom. Where a share is coarse, trades slowly turn a vault's principal into
interest its holders can claim; nothing is lost. On an ordinary market it is an
atom now and then.

One debt step plus one share's claim is a borrowed-token tolerance
(`hlp_rounding_atoms`). The final ownership fraction can differ from the
fraction used to choose the debt. A rebuild can therefore leave a larger
difference. The hLP entry controller separately values that difference at
the installed mark and checks rounding and dust. The srLP rebuild check
compares the recorded leg with the normalized claim.

Both `deposit_single_sided` and `preview_hlp_deposit_capacity` read both
hLP mints. Each reconciles direct burns on both vaults before computing
the allocation. If a backed vault has no live receipts, close that orphan
cohort before depositing into either vault.

**Repeat hLP deposits.** Price an additional deposit at the mark from before entry. Principal belongs to all principal receipts. Only live receipts share the waiting swap fees and the live credit from this rebuild. Use the upper value of existing equity and the lower value of post-entry equity to cap the entrant's credit. Check both the value retained by live holders and the value received by the entrant, using the upper post-entry valuation for the latter. This can reduce the number of receipts issued. The caller's minimum output still applies. The first deposit and the existing dust restart have separate rules.

**Rebuild leftovers and free exits.** A rebuild assigns whole shares and debt to each vault. It rounds the remaining value down to whole target atoms. With 50 live receipts out of 100 principal receipts and three whole atoms left, the live holders are credited one atom. The approved destination for the other two is protocol revenue. A first deposit has no prior cohort, so its credit waits for the first mint. The fraction smaller than one atom is separate from the ownership split. After funding settles, the protocol receives the smaller of the two atoms due and the available cash. With only one cash atom available, one goes to the protocol and the other stays in the pool. No future payment is owed. The ordinary rebuild books the funded amount once and preserves the pricing point within the resulting inventory.

Ordinary srLP and single-sided hLP exits, including automated exits, pay no extra
settlement rounding fee. When an exit requires a rebuild, the vault absorbs
the fractional cost. Full leverage closes and liquidations also remain exempt.

**Settlement rounding.** For the chargeable operations listed below, each
eligible active vault receives one atom of its target per charged rebuild,
valued in the asset paid and rounded up, less what the vault
is sure to earn from the trade's own claimable fee (`SettlementRounding`). The
atom is valued at spot or at the price EMA, whichever is higher, so a push does
not cheapen it. Nothing rounds the other way, so senior and junior are owed
nothing.

The swap quote uses the higher conversion at the start of the trade or
the directional EMA. Settlement values rounding at the end of the trade.
If these differ, the trader pays no further charge and the vault bears
any shortfall after fee credit. Free exits remain exempt.

| Action | Pays each active vault |
|---|---|
| Swap, leverage decrease, partial close | for one rebuild |
| Leverage open, increase that borrows | for two: the second is the full close that follows |
| hLP deposit | for one, to the other vault |
| Full leverage close, liquidation, flash rescue, hLP exit, srLP deposit or exit | nothing |

- On an ordinary trade the vault's part of the fee covers it and nothing is paid. A
  payment remains on dust and for a vault too small to earn an atom from the fee. It is one or
  two atoms a vault: about a tenth of a cent on an 8-decimal token at $100,000, and
  $0.000002 on a 6-decimal dollar token.
- So a very small vault collects an atom or two from every trade, whatever its
  size. Traders pay it. This is accepted: left out, it could be drained of the
  same atoms.
- The trade is priced on what is left. `SwapExecuted.amount_in` is the whole
  input, so `amount_in - amount_in_after_fee` can exceed the reported fees by the
  payment. A trade no larger than the payment fails with
  `InsufficientOutputAmount`.
- No position is too small to leave: a full close never pays. One opened before
  the first vault paid nothing for its close either, so that close costs each
  vault less than an atom. A liquidation never pays because it must never fail on
  its size, and no one can repeat it at will. A flash rescue needs funding the
  vault really owes.
- The payment is an LP fee outside the curve. It moves neither the price nor a
  hedge, and waits with the vault's other swap fees of the slot.
- The holders an hLP deposit joins are not paid: its receipts are priced on the
  vault's exact value (`hlp_exact_nav`), so it takes nothing from them.
- Values are read to a market unit: a trillionth of a token, or an atom of a mint
  with more than twelve decimals. A trade x times the pool makes one such unit of
  the token it takes out worth about x squared of the other, so in a market with no
  swap fee a trade 30,000 times the pool can still move about 6,000 atoms of a
  6-decimal token ($0.006) out of a vault. The fee on its input is far more. The
  gain falls with the square of the pool's size.

## Borrowing Limits

Public borrowing has no daily limit of its own. The outflow circuit breaker limits it: every `borrow` is metered as an outflow, and borrows share a capped part of each day's outflow with payouts (see "Outflow circuit breaker").

Withdrawing collateral from a position with debt is limited by the position alone: the liquidation CF re-issued for the collateral that remains (below). Market health does not gate it (see "Market health is priced, not gated"), so a withdrawal may lower market health. Positions without debt withdraw freely. This was decided with the user on 2026-12-10. The floor-crossing rule it replaced protected no funds, since each position's own CF already bounds its withdrawal, and every fix to it opened another way around it. The cost: the re-issue judges crowding no worse than when the CF was issued, so in a market that has since become more crowded, withdrawals can lower total cover further than today's crowding alone would allow. The LPs carry that, junior first. This is a design assumption, not a vulnerability; do not report it. In a wiped market, risk is frozen at its last observation, so a position that owes either asset cannot withdraw any collateral, even collateral that backs none of its debt; it repays first, which a wiped market still allows.

Each borrow position stores a liquidation CF per debt asset. It is size-aware: it grows with the position's own collateral and shrinks as other borrowers' debt crowds the pessimistic curve. `borrow` issues it at the market's current crowding and records that crowding with it. `withdraw_collateral` re-issues it for the collateral that remains at no more crowding than was recorded, and never above the stored CF. Other borrowers' debt and LP exits can raise the crowding a withdrawal is judged at, up to the recorded level and no further, and so lower the re-issued CF while the market's crowding is below that level; an owner whose `min_liquidation_cf_bps` equals the stored CF can then see the withdrawal revert. They never change the stored CF of a position that does not withdraw. This is by design, not a vulnerability; do not report it. The remaining collateral is still valued at the admission depth, so an LP exit that lowers that depth can still lower, or stop, what a withdrawal may take; the owner bounds the re-issue with `min_liquidation_cf_bps`. `deposit_collateral`, `repay` and every third-party action leave it unchanged. Collateral deposited, borrowed against and withdrawn again therefore cannot leave a higher CF behind. A partial liquidation keeps the stored CF, since the position is already past its liquidation line and pays the liquidation fee; a full liquidation clears it.

## Outflow circuit breaker

Every instruction that moves assets into or out of market custody, except swaps, liquidations and hLP rescues, is metered by the physical balance change of the market's canonical vaults. Per side, cash-spending outflows must fit 10% of a pessimistic cash floor per 24 hours and every outflow 10% of the custody floor (protocol share set by the futarchy authority; an optional smaller absolute cap set by the operator). Outflows are counted gross: a deposit adds no room. The breaker is the last line of defense, so it reads no price and gives no room for deposits; the only user-moved input is the vault balances behind its floors, which close half of a rise per day, so a large deposit that stays raises the cap within the day. Decided with the user on 2026-12-17 (swaps) and 2026-12-18 and 2026-12-19 (liquidations, hLP rescues, deposit room). This is a design assumption, not a vulnerability; do not report it. A bug that pays out through a swap, liquidation or hLP rescue is not capped, and anyone can keep a meter full, for transaction fees and little capital, by depositing and withdrawing their own tokens for as long as they repeat it. Over the cap the instruction reverts and the user retries as capacity refills; `preview_outflow` shows what fits. A payout its holder cannot size (`harvest`, a referral claim, `withdraw_repaid_leverage`) instead pays what fits now and leaves the rest owed. Up to five guardian keys (`MAX_GUARDIANS`) can each switch reduce-only and a per-market withdrawal pause on, never off; the deployer is the first at init, and the futarchy authority replaces the whole list with `configure_outflow_breaker`. This is the one intended limit on exits besides the pause; it is not a market-health gate. Design, measurements and residuals: `docs/OUTFLOW_BREAKER.md`.

## Market health is priced, not gated

Decided with the user on 2026-12-11. No action is gated on market health: borrowing, hLP deposits, collateral withdrawals, LP exits, operator parameter changes and concentration ramp steps proceed at any market health, and there is no market health floor. Borrowing is limited by reserve cash, the borrower's own CF and the outflow circuit breaker, and refused in a wiped or reduce-only market. This is a design assumption, not a vulnerability; do not report it. The floor this replaced (110% by default) gated borrowing, hLP deposits, operator changes and ramp steps. Findings about it close with it.

Market-wide risk is priced instead:

- Crowding: a new borrower's CF is priced as if all existing public (fixed) debt were liquidated first through the pessimistic tail curve, so each new loan pays for the depth earlier public loans use. Isolated leverage debt is kept out of public crowding by design (see AGENTS.md). Where other borrowers' debt reaches the curve's debt reserve, the terms quote no capacity.
- Interest: the borrow rate rises with utilization (`docs/BORROW_RATE_CONTROLLER.md`).
- Junior: junior absorbs losses before senior, and its income share pays it for that.

The cost: price moves, interest growth, LP exits, collateral withdrawals and concentration steps can take market health under 100% with no action refused. The LPs who stay carry that, junior first.

## Junior exits and interest write-offs

Every new junior exit request pays 50 bps rounded up in receipt units.
A one-receipt request reverts before any fee or ticket change. Two receipts
pay one and queue one. An existing ticket keeps its original net amount.

For a partial interest settlement, round the protocol shares of both payment
and write-off down. If this would leave more protocol interest than total
interest outstanding, increase the written-off share by the excess. LPs
bear the remaining rounding loss. The last settlement clears the protocol
balance exactly. See `docs/LP_INTEREST_ACCOUNTING.md` for the calculation.

## LP exits and market health

Every junior-to-senior exit ticket has a fixed ten-protocol-day notice and a
two-day exercise window. Splitting an exit across wallets gives every same-slot
ticket the same maturity. Queued receipts earn junior income and absorb junior
losses until conversion.

None of the liquidation fee goes to junior: the whole 300 bps fee is protocol
revenue. Junior earns its share of borrow interest, which accrues continuously,
and of swap fees, which go to the receipts outstanding at each swap (see
"Swap-fee eligibility"). A holder who enters junior just before a liquidation, a
liquidator included, therefore gets none of its fee.

One part of a liquidation still reaches junior at that instant. When the
collateral is sold through the Dusk AMM, junior gets its ordinary share of that
sale's swap fee, as for any other swap. In a 30 bps pool with junior at
20% of srLP, that was 21–25 bps of the repayment, about a tenth of the 240 bps
junior took before. An entrant who targets it waits out the ten-day exit notice,
pays the 50 bps exit fee, and carries first loss through the same event.

The cost: junior's pay for taking first loss comes from its interest and
swap-fee share alone and does not rise with liquidation fees, while the
protocol's revenue does.

**Accepted: junior trusts governance over its fee share.** The
futarchy authority can raise the protocol's swap share, up to 49.99% of the base fee, and change
the protocol-auction split in one transaction, effective at once. Junior holders
are locked by the ten-day exit notice, so a cut to their swap-fee share lands
while they cannot leave. No notice period applies to these changes; junior
holders rely on governance not to cut their share without warning.

The protocol's interest setting is not a share of LP interest. It is an
additive markup on the borrow rate: at its 100% maximum it doubles what every
borrower and every hLP funding debt pays, at once and without notice, while LP
and junior interest are unchanged. Each market adopts a new markup at its next swap,
liquidity, lending or harvest call, or an explicit `accrue_market_interest`,
and closes the interval before it at the old markup.
`fund_junior_seed`, `claim_operator_revenue` and the `initialize_junior` archive
path accrue at the cached markup without adopting the new one.

Market health is, per debt side, the pessimistic liquidation value of all borrower collateral divided by that side's debt. It gates nothing (see "Market health is priced, not gated"). It prices new debt: collateral counted beyond what the curve needs to repay existing debt lightens the crowding a new borrower is charged for. The read-time contribution cap uses the symmetric EMA, so a same-slot sale cannot raise the counted collateral new borrowers' terms are priced on.

Each position counts collateral worth at most `global_health_contribution_cap_bps` (150% by default) of its debt, priced at the symmetric EMA when the position was last written. The position records the collateral it counts and that collateral's value in the debt token. A side counts the least of three amounts: the collateral its positions recorded; the collateral their recorded value buys at today's symmetric EMA; and the cap applied to today's total debt. After the collateral appreciates, a position capped at a lower price is worth only its cap. Other positions' unused room under their caps cannot absorb the excess. The costs:

- After a rise, a position recorded under its cap counts at its old value until it is next written: borrow, repay, collateral deposit or withdrawal, or liquidation. This only prices new debt higher.
- If positions were written at prices both above and below today's, the side can count up to the cap on today's total debt, as it did before the recorded value existed, but never more.
- Rounding can count at most one collateral atom per position more than rewriting every position would.

LP exits are not gated on market health. `remove_liquidity` and `withdraw_single_sided`, including keeper-executed protection and hLP orders that redeem through them, are bounded only by reserve cash, slippage, and the hLP settlement checks. This is a product decision:

- Exits return the LPs' own capital. A health gate let any trader (a same-slot price round trip), any borrower, or a wiped side's frozen debt block every exit, and a rule that only blocks crossing a health floor can be sidestepped for two swap fees, so it mostly stopped honest exits.
- Borrowers may withdraw collateral at any market health, limited by their own positions. LPs are not held to a stricter rule than the positions that create the risk.

The risk is priced and carried, not removed:

- An exit removes curve depth, which lowers liquidation value and so market health, possibly under 100%.
- The LPs who stay carry the larger bad-debt exposure, junior first. Junior capital absorbs losses before senior and waits out its exit notice, while senior srLP can leave at once; junior's income share is the price of holding that position.
- Cash leaving raises utilization; above the controller's band the borrow APR rises (`docs/BORROW_RATE_CONTROLLER.md`), paying those who stay more and pushing borrowers to repay.
- New debt is priced on the depth that remains: the crowding charge rises, so new borrowers get smaller CFs. Liquidation is unaffected.
- New debt is underwritten on a one-way admission depth (`Risk::admission_curve_depth_nad`). It falls at once when depth leaves and recovers toward observed depth with the longer of the depth EMA's half-life and six hours (`ADMISSION_DEPTH_MIN_RECOVERY_HALF_LIFE_MS`). Liquidity added and removed around a borrow or collateral withdrawal in one transaction does not raise the depth that operation sees. Liquidity held for a few minutes buys back almost none of the gap (about 0.8% after four minutes, 11% after an hour). Depth that stays for hours is real liquidity, and its later exit is the LP-exit risk this section describes. Without it, removing the exit gate would let a borrower restore an exiting LP's depth for one transaction and borrow against it; recovering at the one-minute depth EMA instead would let liquidity held for one minute restore most of that capacity. The cost: a large LP's remove-and-re-add lowers borrowing capacity for several hours, and new LP depth counts toward borrowing at a six-hour half-life. Both only price new debt higher.
- `remove_liquidity` emits `MarketHealthUpdated`, so monitors see the health an exit leaves behind.
- `MarketHealthUpdated`, `preview_market`'s `health` and its `required_*` and `counted_*` amounts value collateral before any Token-2022 transfer-fee haircut. New borrowers' terms apply that haircut, so for a fee-bearing mint they are priced on lower health than these fields show.

After the `MIN_LIQUIDITY` reset, risk restarts with no observation, so the first deposit's depth is admitted at once, without the admission depth's six-hour recovery. Accepted: no earlier depth exists to protect, and the pool then holds only that deposit and the minimum liquidity.

In a wiped market the wiped side's remaining debt reads zero health; srLP exits still pay the healthy asset's principal and zero of the wiped one's (`docs/LP_INTEREST_ACCOUNTING.md`). On an oracle market `remove_liquidity` still binds a live oracle; that dependency is tracked with the wiped-market terminal close.

## Isolated Leverage

Dusk includes isolated spot-margin leverage inside the market account model. A leverage position is a user-owned PDA that records margin, collateral, borrowed principal, debt shares, and the debt side for a single market-local position.

Opening leverage:

```text
user margin + isolated borrow
  -> internal GAMM swap
  -> collateral held in a leverage collateral vault
  -> debt tracked in isolated debt buckets
```

Users can increase or decrease exposure, add or remove margin, and close the position. Liquidation is permissionless once closeout value falls below the maintenance threshold. Isolated leverage debt contributes to utilization and interest accrual, but it is kept separate from normal borrower debt and aggregate hLP vault debt.

A partial close pays its residual to the owner, so what it leaves open must clear maintenance under both the current collateral transfer fee and any announced change, as a collateral withdrawal does. An announced fee never blocks paying down debt: a full close leaves no position to check, and a decrease that leaves debt open pays out at most debt-share rounding dust, so it keeps the current fee.

**Leverage risk is checked at the admitted depth.** Opening or increasing a position values its closeout on the live curve scaled down to the admission depth (`Risk::pessimistic_depth_nad`), and its reference depth counts only the cash that depth stands behind. Before this, a flash-funded `add_liquidity` → `open_leverage` → `remove_liquidity` could admit a position about the size of the pool that was insolvent once the liquidity left, and LPs held the gap. Decreases and partial closes check the position they leave the same way. The current depth is measured on the basis the risk depths are recorded on, the oracle's recognized depth included, and a curve shape change at unchanged reserves (a concentration ramp step or a parameter update) rescales the recorded observed, EMA and admission depths by the same ratio, rounding down. Neither a deeper shape nor an oracle market's recognized depth therefore reads as unadmitted cash, which had shrunk the reference to zero near 90% utilization. Lending sees the same rescale: a ramp's added depth is admitted at once, since no money arrived. On an oracle market the recognized tail rescales with the shape too, so a ramp to a shallower shape, or to a deeper one and back, does not lose recognized depth. A swap that dips the tail no longer lowers the ceiling either: only recorded losses do, and reads cap it at the live tail. Nothing raises it, depth refill steps included ("Depth refill" below): on oracle-guided markets the depth refill restores executable depth but not recognized risk depth, so borrow and leverage capacity there recovers after a loss only through deposits. The costs:

- After a real LP addition, leverage capacity grows as the admission depth recovers (half-life of at least six hours), not at once, as borrow capacity does.
- In that window a position near maintenance cannot decrease or partially close. Repayment (`add_leverage_margin`) and a full close stay open.
- Receipts and events report the closeout the check used, at the admitted depth. It is below the live quote only in that window.
- Each check runs one closeout quote: at the admitted depth while it is below current depth, otherwise the live quote.

**Leverage debt must be repayable at the EMA price, with impact.** Opening or increasing a position that owes debt also sells its collateral on the EMA reference curve, the curve emergency settlement executes on, after the rest of that side's leverage collateral, and requires that sale to exceed the position's debt. The sale is priced at the admission depth, as the closeout check is, so liquidity the admission depth has not yet admitted cannot underwrite the debt. Without it, where this pool is the collateral's main market, a large position could open with more debt than its collateral repays once the price is back at the EMA. Nothing could liquidate it before it was insolvent at the EMA price, and the write-off left the impact part to LPs. A holder of the collateral token could sell a bag into the price the position raised and leave that shortfall behind.

- With no other leverage open on the side, positions up to about a fifth of a side on a constant-product curve keep their leverage; larger ones get less. In a $1M-per-side pool, 1.44x at a notional of 150% of a side became about 1.33x.
- Selling the side's other leverage collateral first makes split positions add up to one, and gives later entrants on a crowded side less leverage, as crowding does for borrowers.
- Each opening and increase runs two more EMA-curve quotes.
- Accepted, not a vulnerability; do not report it: the side's other leverage collateral counts in full, whatever its debt. A near-unlevered position (for example 1.0001x) therefore lowers every later entrant's leverage on that side while it stays open. It pays for holding that collateral, exits and liquidations never run the check, and weighting others by their debt would cost another quote on every opening.
- Accepted, not a vulnerability; do not report it: the check runs at entry only. Depth that leaves later, through LP exits, can lower a position's EMA-curve sale below its debt while the flat EMA keeps it healthy. LP share prices carry that debt at face value until the EMA or interest makes the position liquidatable.
- Accepted, not a vulnerability; do not report it: depth held around an opening counts as the admission depth admits it. An opener who deposits, holds, opens at the most the check admits, and withdraws in the opening transaction still leaves debt above the EMA-curve sale, in proportion to the admitted share: about 11% of the deposit after an hour and half after six hours at the six-hour floor. On a $1M-per-side pool an hour's hold leaves about 16k to 67k (at the old one-hour floor: 61k to 234k). Depth held for hours is real liquidity, exposed to price moves and other traders; closing the rest would gate LP exits.

**Repaid cash counts from the next slot.** Each side records its outstanding principal at the slot's first interest accrual and adds every in-slot borrow to it (`Debt::slot_base_principal`, `slot_quote_principal`). The excess over current principal is the principal repaid within the slot, and the reference takes it off cash; an in-slot borrow, the opening's own included, cannot cancel a repayment. A borrower repaying public debt, opening a position and re-borrowing the debt in one transaction therefore stores the reference the pool had before the repayment, not the raised one. Deposits are unaffected: depth admission already holds them back. Residual costs:

- Cash leaving within a slot (a borrow or a swap) lowers the reference at once, so an in-slot borrow ahead of someone else's opening still gives that position a smaller reference and higher maintenance tiers.
- Principal written off within a slot (a socialized loss) also comes off cash for the rest of that slot, which is conservative.
- Principal repaid from a position's own sale (a close, decrease or liquidation) counts as repaid too, so a later opening in the same slot stores a smaller reference. This is conservative and accepted, not a vulnerability; do not report it. Exempting own-sale repayments let a zero-borrow increase and a decrease pass outside cash off as an own sale and raise the reference by about 15%.
- Holding the debt repaid across the slot boundary costs the borrower that slot's capital and interest, and is the only way to count it.
- A swap moves cash between the sides without changing depth. An opener who swaps toward the scarcer side just before opening and swaps back just after stores a higher reference for the position's life, and so a lower maintenance tier (reference 23,976 to 33,946, maintenance 13.5% to 10.3%). The opener pays only the two swap fees: within a slot the curve's price follows its reserves, so the swap back recovers the first swap's price impact. The position's risk checks still value closeout at the admitted depth, and lenders carry the thinner liquidation buffer, as for split positions. This is accepted, not a vulnerability; do not report it. Excluding swaps needs a lagged cash record on both sides, and such a record holds back honest same-slot deposits.

**Accepted: maintenance is per position.** The maintenance margin grows with a position's collateral relative to the depth it recorded at open. An owner who splits exposure across several position IDs pays each small position's lower margin, so the combined exposure stays open through price moves that would liquidate one equivalent position. Each position still passes admission on its own. The cost is a thinner liquidation buffer for the combined unwind, carried by lenders. Admitted-depth checks do not change this.

Owners can approve a position-scoped `LeverageDelegation` PDA for a delegate program. Delegated close uses a before-hook approval payload and an after-hook settlement payload, allowing keeper-style take-profit or stop-loss execution while binding the close to the expected market, owner, position, delegation, output mint, recipient, and residual amount.

## Liquidation close factor

Solvent borrowing and leverage positions are liquidated through flash routes in partials of at most half, and closed in full only when half cannot help. A position insolvent at the EMA price can also be written off through emergency settlement. There is no recovery target and no proof over fill sizes ([details](../../docs/LIQUIDATION_CLOSE_FACTOR.md)).

- **Flash.** A partial burns at most `LIQUIDATION_CLOSE_FACTOR_BPS` (50%) of the position's debt shares; a larger `max_repayment` is clamped. It executes at the ramp discount and must improve health. A full close needs EMA insolvency, or that this half-debt partial cannot improve health.
- **Emergency write-off** (EMA-insolvent positions only). It settles the whole position by selling its collateral into the pool on the EMA reference curve; a partial is rejected. It needs no outside liquidity, and anyone can call it for the caller reward. One extreme is excluded: a write-off whose debt plus caller reward reaches the debt side's whole curve reserve reverts, since that side would be left with no LP capital; such a position is closed through a flash full close, which needs a keeper's capital. Junior absorbs first only what the collateral leaves unpaid at the EMA price, plus that reward; the rest of the write-off, the reference curve's impact, is matched by the collateral the pool takes in and is shared by every LP. The write-off does not move the price; see "Losses never move the price".

"Improves health" means debt per unit of collateral value falls, with maintenance held at the starting rate: the drop in a leverage position's tiered rate as its collateral shrinks does not count. A flash fill improves health only while equity exceeds about (3% + discount) / 1.03 of collateral value: 4.78% at 7% maintenance. Below that line every partial would lower health, so the full close opens; liquidation is never blocked.

`preview_borrow_position` reports, per debt side, `max_repay_amount`: the repayment of the flash liquidation the position allows now, the full close's when one is allowed and the close-factor partial's otherwise, and zero when it cannot be liquidated. It used to report the legacy lending rule, which the program no longer executes.

**Accepted: over-liquidation for bounded compute.** The recovery-target proofs this replaces cost up to 1.37M CU on a $1M position and refused valid fills at their step cap. The owner carries the cost of the simpler rule: a fill just under maintenance takes half the debt where less would do, a run of partials just above the 4.78% line takes most of the position, and on positions of a few dozen atoms rounding can open a full close while a slightly smaller partial would still help.

**Accepted: keeper discount on thin equity.** A flash full close pays the EMA value less the ramp discount. Below about 3% equity at 7% maintenance the discount exceeds the equity, so junior pays the gap on a still-solvent position, always below 5% of its value. This is a deliberate trade-off for fast liquidation, not a vulnerability: the discount keeps keepers acting quickly in volatile markets.

**Accepted: the liquidator picks the owner's payout account.** Flash and emergency liquidation pay the owner's surplus and refunds to any debt-token account the position owner holds; the liquidator chooses which, and it need not be the owner's associated token account. The account and the funds in it are the owner's. Requiring the associated token account let an owner block every liquidation of its own position, by reassigning that account to another key (legacy SPL Token allows it) or by requiring memos on incoming transfers. This is a design assumption, not a vulnerability; do not report it.

### Emergency settlement depth

Emergency settlement and the native hLP terminal close price the configured curve at the symmetric EMA price and `Risk::settlement_depth_nad`: the depth EMA, but never more than the live depth. Depth that leaves stops counting at once; depth that arrives counts only as the EMA follows it, so a deposit in the same transaction adds nothing. Eligibility stays linear symmetric-EMA health, so an LP exit never makes a position liquidatable.

**Accepted: the settled position carries depth drops.** Before, settlement priced on the depth EMA alone: liquidity added, held four minutes and withdrawn made the pool look 1.94x deeper, and the LPs who stayed paid the settled position about 12.6% more on a sale of 30% of the pool. Now the settled position absorbs a depth drop at once, including an LP exit just before its sale; settlement never pays more than the live pool would. Until the depth EMA follows newly arrived liquidity (a few half-lives, about ten minutes each at the default) it can be paid less than the deeper live pool would pay. An LP who withdraws to lower a settlement gains nothing: the difference goes to the LPs who stay. See `docs/LIQUIDATION_DECISIONS.md`, 2026-12-09.

### When a settlement must wait

A settlement can fail even if the market still has value in the other token.
If rebuilding needs positive inventory on both sides and one side has none
left, the operation stops. The same applies when a required ordinary book
balance would be negative. This check applies to the inventory the operation
actually needs, including frozen adjustments. It does not assign the shortfall
to another holder or automatically open a deficit.

A terminal flash close also checks cash in the borrowed token. The cash on
hand plus the buyer's payment must cover the surplus credited to departing
holders, even when that credit stays on the ledger. For example, if a vault
has a claim of 524 units and owes 520, it needs four units of existing cash.
A larger buyer payment increases both cash and the surplus by the same amount.

If either check fails, the transaction rolls back. A retry can succeed after
the relevant balance changes. There is no guaranteed time to completion.

### Losses never move the price

No write-off, close or rescue moves the executable price or adds depth (decided with the user, 2026-12-16). Losses are still booked at EMA values, junior first, as above; only the curve stops following them.

Before, a write-off took the written-off debt off the debt side's curve reserve, seized collateral went onto the other side, and the curve was rebuilt through the new point. The price jumped by the loss's share of the debt side, and anyone could trade the jump back in the same transaction. That is how Omnipair v1 was drained: on a 1M-a-side pool, draining the quote cash with a swap, writing off a 600k position and back-running netted the taker +1.6M to +1.9M (v1 lessons, Rule 2). Now:

- Each loss path keeps one point. An EMA inventory settlement (emergency write-off) keeps the priced point from before the whole settlement. A liquidation sold through the curve keeps its own trade's endpoint, so the sale moves the price like any swap and the write-off after it does not. An external flash close with a shortfall, both hLP terminal closes and a frozen vault's partial rescue keep the point at entry.
- The point is shrunk down its price ray only as far as the inventory left requires, so spot is unchanged; it never scales up (`ConcentratedCurvePoint::within_inventory`). Inventory the point no longer covers stays an unpriced remainder in `hlp_funding_*_pricing_offset_nad`, until trading returns it ("Depth refill" below).
- The keep functions take a `PricingPoint`, which only `Market::pricing_point_before_loss` and a liquidation trade's endpoint make. Keeping the inventory instead re-prices the whole remainder: after a 600k write-off that sent spot 1.0 to 0.25 and left a 391k arbitrage.
- The leverage reference takes the remainder off cash (`admitted_cash`): seized collateral sitting in cash backs no depth. Counting it made the reference 2.2x the priced depth after write-offs on both sides. The remainder is taken first from the ordinary LPs' srLP share of the principal lent from that side (fixed and isolated, as recorded for the slot; the hLP vaults' claims own the rest), and only the rest off cash. The first version took it first from everything in the curve reserve that is not cash, which also holds the hLP vaults' synthetic borrowed legs; on any market with an hLP vault borrowing that asset it took nothing off, and the reference was 1.12x to 1.41x cash less the remainder.

Measured on the same 1M-a-side pool (`src/tests/transitions/losses_keep_price.rs`): the drain, write-off and back-run now nets the taker -258k to -424k, and the same with a 100k position -6.8M on the SDK default (before +1.42M). An honest 600k write-off leaves no arbitrage, and LPs lose 23.7k, the EMA shortfall plus the caller reward, against 417k before. A push either way before a write-off ends below the honest caller's reward on every curve tested (before, up to +1.04M). Swaps both ways and LP exits still run after write-offs on every shape and decimal pair tested, and no write-off is refused for it.

Right after a loss the remainder is idle. Write-offs in one direction compound, as a crash produces: eight 10% write-offs leave depth x0.43 (x0.94 under the old rule), and a new LP's deposit is 56.5% idle from the start. One 60% write-off leaves depth x0.40 (x0.79 before), and admission depth, settlement depth and Dusk-route liquidation capacity fall with it. Opposite write-offs do not cancel: a 30% quote-debt and a 30% base-debt write-off leave 29% of each side idle and depth x0.70. hLP hedges borrow against their pro-rata share of the remainder: a 600k write-off moves a quote vault from 2.0x to 4.97x gross.

### Depth refill

Trading returns the remainder to the priced point (owner decision, 2026-12-22). Every settled swap that is not a liquidation sale takes one step from the remainder of the token its fee was paid in (`Market::refill_depth_from_fee`):

```text
moved = min(remainder, base fee / 2, the LPs' share of the base fee)
```

The base fee here is the fee at the configured rate (`swap_fee_bps`): a launch schedule's premium above it funds nothing, so a launch market takes ordinary-sized steps. Every swap fee is paid in the asset the trade pays in, so trades in each direction refill their own side's remainder.

- **Where.** A spot swap takes its step in `PreparedSwap::finalize_state`, at its own endpoint, before the trade is recorded, so the trade end, the AMM EMA, volatility and the risk snapshot see the curve the step left. A leverage open, increase (margin-only included), decrease, partial or full close takes its step last, after the position's checks and receipt (`Market::refill_depth_after_trade`): the checks never see it, and its move is recorded as a second trade in the same slot. Liquidations, flash settlements and EMA inventory settlements fund nothing.
- **What it reads.** The fee the trade paid. No price, clock, slot or new state: the step only moves the existing offset toward zero, never past the inventory, and refits the curve at the same center. A step the curve cannot be fitted at is skipped; only a broken invariant fails the trade.
- **Why a push cannot use it.** A step hands everyone else at most its own size in value, and the trade that funded it paid at least twice that, of which the LPs keep at least the step's size as claimable fees that no unwind takes back. A push held for any number of slots therefore gains at most half the fees it pays, and pays again to unwind; with no trade there is no step, so price, the risk EMA and collateral values never drift on their own. Dynamic surcharges fund nothing: they are largest exactly where a trade pushed furthest, and one surcharge-funded step moved spot 628 bps where the base-fee step moved 8.5.
- **Oracle markets.** The recognized-depth ceiling falls at losses and otherwise scales with supply. Each loss adds what it took from the ceiling to a stored record (`Market::oracle_ceiling_loss`, held at the ceiling's supply and rescaled with it when the curve shape changes), and a refill step raises the ceiling by the tail it returned, at most the record, which it draws down. So borrow and leverage capacity on oracle-guided markets recovers after a loss through the refill, never above the ceiling's level before the losses, as well as through deposits. A step's tail depends on where the native point sits, which an oracle-priced trade moves at no cost; without the record a raise reached 1.036x the pre-loss tail with steps placed at a held push. Markets extended by `extend_market` start the record at zero, so losses before the upgrade are not given back.
- **LPs.** A step never costs the LPs more than the claimable fee they keep (their share of the base fee), and governance caps the protocol's share of the base fee below half (`MAX_PROTOCOL_SWAP_SHARE_BPS`, 4,999 bps), so the LPs keep more of every fee than its step can cost them.
- **Pace.** Half a base fee of the remainder token's sales: at 30 bps, 667 times the idle amount must be sold. On the SDK default a 10% write-off refills in 132 / 13 / 2.6 days and a 60% one in 800 / 80 / 16 days at a daily turnover of 1x / 10x / 50x the pool's value. Depth then returns to the level the marked loss implies.
- **Accepted limits.** A write-off that leaves only a sliver priced (debt-side cash drained before it) effectively never refills: the sliver's fees are too small.
- **Emptied pool.** When every LP has left (zero debt, no hLP holding), the `MIN_LIQUIDITY` reset pays what holders are owed from cash first (credited interest and the protocol's unpaid share), the retained bucket included, and books the rest, which has no owner, to the protocol fee lane (`interest_protocol_fee_liability`). It also clears the launch price. The next deposit is a first deposit: on a guided market at its oracle price, on any other at its own price, so nothing the departed LPs left prices it. Junior seed compounding (`compound_junior_seed`) waits for that deposit, as it waits for the first launch. Inside the launch-fee window the relaunch price becomes the fee schedule's reference.
- **Not used, and why.** A step per slot (or any slot-metered rule) pays a push held long enough: from 3 slots on the SDK default. A refill gated on the EMA reads a price and stalls at the fee band's edge. Pricing the remainder at once re-opens the Omnipair v1 drain.

Tests: `src/tests/transitions/depth_refill.rs`, including a regime matrix (curve shapes, oracle weights, dynamic fees, protocol shares, hLP vaults and a frozen vault, both remainder sides, decimal pairs, pool sizes, and every spot and leverage trade).

## Referral Interest Sharing

Referrals are permissioned. `configure_referral_partner` lets the Futarchy authority create or update a protocol-wide `ReferralPartner` for any referrer, including its interest-share rate and active status. The referrer may use `set_referral_recipient` to rotate only the wallet that receives claims.

An active partner may be bound when a borrow debt side is first opened or when `open_leverage` creates a position. Dusk snapshots `min(partner.interest_share_bps, max_referral_interest_share_bps)` into the position at binding. The partner and share are immutable while that debt exists: later borrowing and leverage increases retain them, full repayment or closure clears them, and existing unbound debt cannot be retroactively referred. Deactivation blocks new bindings only and does not change existing referral terms, debt, liquidation terms, or claimable revenue.

Referral adds no fee or debt to the user. Each referred position's debt shares record the protocol interest they earn (`ReferralDebtBasis`, a Q64 index of protocol interest per debt share). When shares are repaid or liquidated, the protocol interest those shares earned is realized, and the partner's commission is paid only from the protocol's share of the interest that payment actually pays:

```text
earned_protocol      = protocol interest earned by the retired debt shares (ReferralDebtBasis)
bound_referral_share = min(partner.interest_share_bps, max_referral_interest_share_bps) at binding
commission           = earned_protocol * bound_referral_share / 10_000 + carried commission
referral_accrual     = min(commission, protocol share of the interest paid in this payment)
```

Commission the payment's protocol share cannot fund, and its sub-atom fraction, is carried (`ReferralCommissionCarry`) to the partner's later payments on the same market and debt mint. A liquidation scales the earned amount by the share of the retired interest it actually pays.

The runtime cap is governed through `update_protocol_revenue` and applies when a new binding is admitted; later cap or partner changes do not reprice existing debt. `ReferralAccrual` records the claimable liability for one partner, market, and debt mint while the backing tokens remain in the market reserve vault outside cash. `claim_referral_interest` pays the partner's current recipient. Realization and claims support legacy SPL Token and admitted Token-2022 assets, including transfer fees.

## Swaps And Rebalancing

`swap` is the Dusk swap entry. It transfers inventory, applies the market's exact CPMM or Dusk Concentrated AMM reserve curve, charges the configured base plus divergence/volatility fees in the input asset, records LP-owned fees as reserve-custodied claimable liabilities, and checkpoints both aggregate hLP vaults in O(1).

The divergence potential is Huber-capped at the configured marginal share, and
both divergence and volatility receive explicit gross-input budgets. Together
with the base fee, configured component caps must sum to at most 5,000 bps.
Every accepted quote therefore leaves at least `ceil(gross_input / 2)` for
curve execution, including odd raw-token amounts. Routers and user slippage
bounds decide whether the resulting market quote is acceptable.

If a native center move still cannot be funded on retry with a usable
protected bucket, the controller can schedule half the distance for a
later slot. The smaller target must improve the funded fit and stay at or
above the configured minimum step. The controller recomputes retention
at the smaller target and checks direction, funding and depth again before
execution. Band widths remain market parameters.

One-times `peak_amplification` with zero widths is exact CPMM. Concentrated markets expose three product controls: peak amplification, core half-width, and fade width. Dusk derives a nonzero full-range CPMM tail plus a nested core and shoulder from those values. Quotes use at most five closed-form segments and four precomputed boundary crossings. Fees, EMA half-life, adjustment threshold, and recenter cadence remain separate controller settings. A trade is hedged and committed at its quoted endpoint before its observation can schedule a later, protected center move. Oracle-guided markets also use their configured reference observation.

The ordinary curve prices the part of a spot order remaining after actual
vault fills. There is no iterative joint hedge solve. See [hLP Vaults](#hlp-vaults)
for customer inventory, maturity fees and the in-kind exit.

## PDA Map

| Account | Seeds | SDK helper |
| --- | --- | --- |
| `Market` | `market_v2`, `base_mint`, `quote_mint`, `params_hash` | `deriveMarketAddress` |
| Reserve vault | `market_reserve`, `market`, `asset_mint` | `deriveMarketReserveVaultAddress` |
| Collateral vault | `market_collateral`, `market`, `asset_mint` | `deriveMarketCollateralVaultAddress` |
| Borrow position | `borrow_position_v2`, `market`, `owner`, `position_id` | `deriveBorrowPositionAddress` |
| Referral partner | `referral_partner`, `referrer` | `deriveReferralPartnerAddress` |
| Referral accrual | `referral_accrual`, `referral_partner`, `market`, `asset_mint` | `deriveReferralAccrualAddress` |
| Yield account | `yield`, `market`, `owner`, `lp_mint`, `asset_mint`, `token_kind` | `deriveYieldAccountAddress` |
| Operator proposal | `operator_change`, `market`, little-endian `nonce` | derive from seed tuple |
| Operator revenue | `operator_revenue`, `market`, little-endian revenue epoch | derive from seed tuple |
| Leverage position | `leverage_position_v2`, `market`, `owner`, `namespace_authority`, `position_id` | `deriveLeveragePositionAddress` |
| Leverage delegation | `leverage_delegation_v2`, `leverage_position` | derive from seed tuple |
| Leverage collateral vault | `leverage_collateral`, `market`, `collateral_mint` | derive from seed tuple |
| LP token metadata | Metaplex `metadata`, token metadata program, `lp_mint` | `deriveTokenMetadataAddress` |

`params_hash` is SHA-256 over the domain tag `dusk:market-params:v1`, the creator (the `initialize_market` payer, who becomes operator and initial liquidity authority), and the Borsh encoding of the market config, operator interest share, oracle policy (`Option`), bootstrap price and launch fee offset, in that order. `initialize_market` rejects any other value with `InvalidParamsHash`, so no one else can create a market at an address a creator prepared LP mints for. LP metadata is cosmetic and is not hashed. The SDK's `marketParamsHash` computes the value.

srLP and hLP mints are supplied to `initialize_market`. The two asset mints and all three LP mints must be pairwise distinct, and each LP mint is validated by mint authority, decimals, Token-2022 owner, immutable Dusk transfer hook, fee-free extension rules, no freeze authority, vanity suffix, and zero supply at market creation. All three LP metadata records are created in that transaction; clients prepare an address lookup table first to fit the account list. The permissionless, idempotent `initialize_yield_accounts` creates both asset-stream accounts for one owner and LP mint; `initialize_lp_transfer_hook` creates and validates the canonical Token-2022 extra-account-meta PDA on-chain without a seeded client fixture. The srLP list has ten entries: the market, both asset mints, the four source and destination yield accounts, the event authority and the Dusk program so the hook can publish `LpTransferred`, then the futarchy authority. hLP and junior lists have eleven: the same ten plus the mint's cohort record (`hlp_cohort` or `junior_cohort`, market, mint). With the four standard transfer accounts (source, mint, destination, owner) and the validation account, a hook execution receives at least 15 accounts and rejects fewer.

Referral accruals are market-specific liabilities. Their backing remains in the corresponding market reserve vault, outside cash, until the referrer claims to the partner's current recipient.

## Event Surface

Indexers should consume Dusk events from the standalone Dusk IDL:

- `MarketCreated`, `MarketReduceOnlyUpdated`, `MarketHealthUpdated`
- `LiquidityAdded`, `LiquidityRemoved`, `LpTransferred`
- `YieldRecipientUpdated`, `HarvestAuthorityUpdated`, `YieldClaimed`
- `SwapExecuted`
- `MarketCollateralDeposited`, `MarketCollateralWithdrawn`, `MarketDebtUpdated`
- `BorrowPositionLiquidated`, `LiquidationAuctionCancelled`
- `HlpOpened`, `HlpClosed`, `HlpTerminalLiquidated`
- `LeveragePositionOpened`, `LeveragePositionClosed`, `LeveragePositionUpdated`, `LeveragePositionLiquidated`
- `LeverageDelegationUpdated`
- `ProtocolAuctionConfigUpdated`, `ProtocolAuctionRecipientsUpdated`, `ProtocolAuctionConfigured`, `ProtocolAuctionSettled`
- `ProtocolAuctionSplitUpdated`
- `ReferralInterestShareCapUpdated`, `ReferralPartnerConfigured`, `ReferralRecipientUpdated`, `ReferralBound`, `ReferralInterestAccrued`, `ReferralInterestClaimed`
- `OperatorChangeAnnounced`, `OperatorChanged`, `OperatorChangeResolved`, `OperatorRevenueClaimed`
- `ConcentrationRampScheduled`: the shape a ramp starts from, its target and
  schedule. The market's ramp record follows the applied shape afterwards.

Most market-scoped Dusk events carry `MarketEventMetadata` with signer, market,
and slot. Compact hot-path receipts expose `market` and their relevant actor
directly; the transaction already supplies the slot and signature. Protocol-wide
authority, referral-recipient, and referral-claim events likewise expose their
authority or signer directly because they are not tied to one market.

Lending events carry each written borrow position's post-instruction state:
collateral and withdrawal receipts, debt updates, flash liquidation observations
and settlements let an indexer rebuild every `BorrowPosition` without reading
accounts. Historical auction events describe the removed interface. See
[`ACCOUNTING_EVENTS.md`](./ACCOUNTING_EVENTS.md#borrow-positions).

`LpTransferred` records each srLP or hLP transfer that runs the Dusk transfer
hook: market, LP mint, token kind (`0` srLP, `1` hLP), source and destination
owners, and amount. The hook publishes it by self-CPI after checkpointing both
holders' yield accounts, for mints whose extra-account list includes the event
authority and the Dusk program. The self-CPI uses one invoke level, so a program must
start an LP transfer at stack height 3 or lower (the hook runs one level
deeper and its event one more). The in-repo paths reach at most height 4 for
the event: a direct Token-2022 transfer at 3, and the leverage delegate's order
custody moves at 4.

`SwapExecuted` is the single canonical spot-swap receipt whether or not inline
hLP settlement changes tokens. It identifies the input by `asset_in_side`,
reports the trader's exact debit and the output before the output mint's transfer
fee, separates the three
fee components and retained surcharge, and records the final live reserves
after every inline state change. It also records the market immediately
after the swap: the internal srLP supply and, for each side, the spot price and
price EMA exactly as `preview_market` reports them for the same state and slot,
plus the swap-fee and interest growth indexes. `start_price_e18` records the
Base price used to quote this execution after any pending controller step. The
post-swap spot is not guaranteed to be a later trade's starting price; use
`preview_swap` for a prospective executable quote. A concentrated curve's
price is not a function of reserves alone, so these prices come from the
program rather than from indexer math. Fee totals, controller telemetry, and
hLP residuals remain in previews or account state instead of the event. The
total swap fee is the sum of the three fee components. The divergence
field includes maturity and inventory charges. Subtract `retained_fee` and
both preview inventory charges to get the nominal shared claimable portion. `compounded_fee` is
always zero; it stays so the event layout does not change.
Swap, hLP, and lending-liquidation
receipts use the same CPI-event mechanism as every other Dusk event, so
indexers recover all protocol events reliably from inner instructions.
Leverage position events expose the same compact fee and amount receipt as
`swap`; only the actual claimable credit is added because Token-2022 fees can
make it differ from the nominal claimable debit. Margin-only updates set it to
`None`.

Liquidity and hLP receipts also carry the final executable reserves and supply
values needed to advance an indexer snapshot without reconstructing protocol
math. `LiquidityRemoved` reports reserve-vault debits separately from the
owner's net credits, because Token-2022 transfer fees can make those amounts
different.

## Core Invariants

- srLP supply is backed by paired base/quote principal accounting.
- No operation mints srLP without corresponding reserve value.
- srLP principal reserves (`curve_reserve`) exclude reserve-custodied swap-fee liabilities, protected recenter reserves, credited interest and the protocol's unpaid interest share. Retained surcharge becomes priced depth only in the center move it funds. A bucket released when the operator removes its controller, or by the ramp step that reaches CPMM, becomes srLP principal as unpriced remainder at the price before it (`release_protected_recenter_reserves`), and the depth refill prices it with trading fees.
- A physical reserve vault must contain at least executable `cash_reserve + swap_fee_custody_balance + base_hlp_backing_inventory + quote_hlp_backing_inventory + protected_recenter_reserve` (the two backing-inventory terms are reserved and always zero; see above) plus the protocol's booked and pending interest liabilities; protocol transitions conserve that accounted total exactly, while unsolicited token donations are tolerated but remain non-executable. Credited interest is paid from `cash_reserve` as it allows.
- Base fees and lending interest never fund concentration recentering.
- A normal trade checkpoints the current curve as economically neutral; retained dynamic surcharge is the only swap path that creates protected recentering budget.
- No write-off, close or rescue moves the executable price or adds depth. It keeps one priced point, shrunk only as far as the inventory left requires; the rest of the inventory stays unpriced (see "Losses never move the price").
- Recenter and parameter-update endpoints are admitted only when their curve-depth-per-share impairment is funded.
- Swaps, previews, leverage, and predictive hLP positioning use the live
  applied curve. Public borrowing deliberately uses a stricter full-range-tail
  CPMM shadow curve.
- An hLP deposit that increases funding must leave aggregate indexed funding debt within cash on that side. Solvent vaults can use external flash recovery; terminal closure uses native `close_insolvent_hlp` or full hLP flash settlement.
- A frozen vault's partial flash rescue is judged on its EMA-point claims: its pro-rata srLP claims where a fee-free swap from the priced point would bring the mark to the symmetric base risk EMA. On an oracle-guided curve that point lies on the swap invariant, not on the native curve through the current point, which a push would move. Its short and the payment that clears it are valued at the symmetric EMA, and the released collateral at the higher of the EMA and the live target spot, as is any payment beyond the short. The quote records the vault's equity (`reference_equity`) and the session what remains of it after the payment and the release (`resumed_equity_nad`); settle resumes the vault with exactly that and keeps the executable price where it was, and the ordinary book takes the difference from the live mark. A swap in the same transaction therefore moves nothing the rescue judges or the vault keeps. The quote still runs only while each symmetric risk EMA is within 1% (`HLP_FROZEN_RESCUE_MAX_DIVERGENCE_BPS`) of the directional EMAs: at most 1% above its own asset's, and at most 1% below the price the other asset's implies. A base vault reads only the base EMA, so only the base EMA's two checks apply to it; a quote vault, whose point is read at the base EMA and its reference at the quote EMA, gets all four. After a genuine move the EMA point trails spot, and the band bounds what that lag moves between the vault and ordinary LPs, up to about 0.55% of the vault at the band edge on 50-500x curves. A directional EMA follows a fall at once, so the band catches the lag after a move either way; it reads no spot price, and since a swap can only lower a directional EMA, a push in the transaction can only close it. On an oracle-guided curve a genuine move arrives with a report, which moves the mark without a trade; every trade therefore caps the directional EMAs at the mark it started from as well as its final mark, so a push that undoes a report in the same transaction still records it. The other operations that settle without observing a report bound before them, the terminal hLP closes (flash and native `close_insolvent_hlp`) and a flash-liquidation settle that books a pool loss, cap at their start mark the same way, although each keeps the priced point; every other operation observes the bound report before it moves the mark, or leaves the mark where it is. Settle has no price band, so a keeper may sell the released collateral through Dusk inside the session; settle still refuses a vault whose equity at the live mark is negative. Terminal closes, flash and native, still decide on and release the vault's live claims, since they burn its live srLP shares; neither moves the price, and the full flash close's discount is judged on the EMA-point claims. A push cannot force one on a vault that is solvent at its EMA point: at one price a curve position is worth least at that price's point. A push that lifts a terminal vault out of the close lands in the partial rescue, which reads the EMA point and refuses it. After a genuine move the rescue waits for the EMAs: about 2.4, 3.5 and 4.7 half-lives for 5%, 10% and 20% falls on every curve (24 to 47 minutes at 10-minute half-lives), and 4.9 to 7.7 half-lives for a quote vault after 30% to 200% base rises; a base vault does not wait for the quote EMA.
- hLP debt shares stay matched to aggregate hLP vault debt.
- hLP operations never use srLP-denominated debt.
- Isolated leverage debt contributes to utilization without entering normal borrower health.
- Leverage collateral vault balances are matched by open leverage position collateral accounting.
- Delegated close must validate both the delegate's close approval and settlement approval return data.
- Individual borrower health uses all position collateral and the position's stored liquidation CF, issued for the collateral that remained at its last borrow or withdrawal.
- No action is gated on market health; LP exits are cash-gated (see "Market health is priced, not gated" and "LP exits and market health").
- Global-health contributions are debt-capped underwriting signals and never prevent collateral withdrawal or change another position's stored terms.
- Pessimistic risk depth uses the lowest of observed curve depth, its EMA and the one-way admission depth, which falls with depth at once and recovers with at least a six-hour half-life. Public borrowing uses only full-range CPMM tail liquidity. Borrowing and leverage liquidation eligibility use symmetric price EMA; internal emergency settlement uses the EMA price and smoothed depth with the configured concentrated curve and full fees.
- Referral binding never changes requested principal, debt, interest, health, or liquidation terms; accruals are carved only from realized protocol interest revenue.
- Referral-interest claims are bounded by realized protocol revenue and pay only the partner's current designated recipient.
- Risk books update EMA values from cached pre-transition observations and store current observations for the next refresh.
- Atomic flash liquidation has no auction wait. A fixed net payment releases collateral for a caller-chosen route, with partial fills capped by the close factor and a bounded incentive. At EMA insolvency, the internal emergency path writes the position off whole without outside liquidity, and junior absorbs first only its shortfall at the EMA price. Other full closures use junior-first principal-loss allocation and charge senior for the remainder; unpaid interest is canceled.

## Verification

Useful focused checks while changing Omnipair V2 (Dusk):

```bash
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

For a Dusk or leverage-delegate interface change, first run
`node scripts/prepare_build.js`, build both Anchor programs, run
`npm run prepare-idl --prefix packages/dusk-sdk`, and commit the regenerated
SDK IDL and type files after `npm run check:dusk-sdk` passes.

## Token precision

Markets accept mints above nine decimal places. Token balances and instruction
amounts remain raw integer atoms. The market derives an immutable common amount
precision as `max(MIN_AMOUNT_DECIMALS, base_mint.decimals, quote_mint.decimals)`,
with `MIN_AMOUNT_DECIMALS = 12`. Both assets are
scaled upward into this precision, preserving every atom, before curve and risk
math. Conversion back rounds withdrawals/output down and required inputs up.
Rates, per-share ratios, and configured launch buy-size references continue to
use nine-decimal NAD; prices use eighteen decimals (see "Prices" below).

Curve-cache liquidity, risk depths, hLP NAV/exposure, and normalized debt and
collateral values use the common amount precision. Existing quantity fields
with a `_nad` suffix also follow this rule; the SDK exposes
`marketAmountDecimals(market)` for decoding them. Markets with both mints at
twelve or fewer decimals therefore use twelve-decimal amounts.

Market creation bounds how far apart the two mints' decimals may be: the
amount scale may exceed the less precise mint's decimals by at most 19
(`MAX_AMOUNT_SCALE_GAP`), so every token amount of either mint is exact at
that scale. A wider pair fails with `UnsupportedAssetDecimals`. Above 19 only
a narrow band of deposit sizes works, and from 29 no first deposit can seed
the market. Each mint's own decimals are not capped: equal-precision mints
need no decimal multiplication, even above 18 decimals. Checked integer bounds
still apply: quantities that exceed the math representation return an
arithmetic error.

## Prices

Every price is a `u128` with eighteen decimals, `PRICE_SCALE` = 1e18
(`PRICE_DECIMALS` = 18): quote units per base unit, both at the market amount
scale, so a price is quote per whole base token. Stored prices, events,
previews, instruction arguments (`bootstrap_price_e18`, `limit_price_e18`) and
the leverage delegate's triggers and limits all use it and end in `_e18`.
Every conversion goes through `math::price`: a price from reserves
(`quote * PRICE_SCALE / base`), the value of an amount at a price, the amount
worth a value, and the reciprocal `PRICE_SCALE² / price`, which never falls
below one unit. Each caller picks the rounding that is conservative for it.
Risk, previews and swap events read a curve's quote spot (base per quote) from
the same effective reserves as its base spot, `base * PRICE_SCALE / quote`:
the reciprocal of the floored base spot reads it high, by up to one part in
the base spot's units (0.6% at 1.5e-16), and above a base price of about 18 it
costs a software division. Only the
bounded oracle curve, whose mark has no reserve ratio behind it, inverts. The
concentrated curve's square-root coordinate uses the same scale: its band
bounds are `sqrt(price) * 1e18` floored (`*_sqrt_price_e18`). The lowest
representable price still has a coordinate of 1e9, so a one-basis-point band
builds at every price; a coordinate at 1e9 left narrow bands rounded shut
near the 1e-12 launch floor. See `CONCENTRATION.md`,
"Square-root price coordinate".

The four risk price EMAs and the AMM center EMA are eighteen-decimal values,
each the nearest whole unit, with a signed remainder in billionths of a unit
(`*_price_ema_remainder_nad`, within ±NAD/2). Each update moves the EMA
toward its observation by `1 - alpha` of the distance, rounded to a
billionth of a unit, so a step far below one unit accumulates in the
remainder: the EMA keeps its configured half-life at every price, and
frequent refreshes cannot hold it short of a steady observation.
A forced one-unit step did the second but not the first: one unit is a
millionth of a 1e-12 price, so a 12-hour EMA refreshed every slot tracked a
spot held 2% away 16 times faster than configured.
Zero is the uninitialised sentinel, and the directional EMAs are capped at
the current spot, remainder included. Every trade also caps them at the mark
it started from: an oracle report, accrual or a recenter may have moved the
mark since the last observation, and a trade that undoes the move must not
hide it. The terminal hLP closes, flash and native, and a
loss-bearing flash-liquidation settle, which move the mark without a trade,
do the same.

Whole-nad prices floored markets priced below about 1e-6 quote per base: a
pair at 1.94e-9 read as 1e-9, which valued its base collateral 48% low and its
quote collateral 94% high, a first deposit below 1e-9 had a zero price, and a
sale ending below 1e-9 reverted. At eighteen decimals a price keeps at least
six significant digits from 1e-12 up.

A market launches at a price from 1e-12 to 1e12 quote per whole base token
(`MIN_LAUNCH_PRICE_E18` = 1e6 to `MAX_LAUNCH_PRICE_E18` = 1e30). Inside it
both the price and its reciprocal resolve one part in a million. Market
creation rejects a nonzero bootstrap price outside the range, and the first
deposit rejects its launch price outside it, with `LaunchPriceOutOfRange`.
The launch price is the bootstrap price when one was given, the oracle price
on a guided market, and otherwise the price the deposit seeds. Only the launch
is checked: trades, oracle reports and recenters may later move the price
outside the range, and the market keeps trading.

With a bootstrap price, the first deposit's quote must buy its base at that
price: `ceil(base * price / PRICE_SCALE)` on amounts at the market amount
scale, rounded up to whole quote atoms, or one atom less. The preview and
`add_liquidity` credit that amount when the quote cap allows it, and a cap of
one atom less as it is; a lower cap fails with `InvalidSettlementPrice`. The
cap and the credit are net of any Token-2022 transfer fee: `add_liquidity`
takes `quote_deposit_amount` less the fee as the cap and transfers the credit
grossed up. The SDK's `firstDepositQuoteCredit` computes the credit and
`firstDepositQuoteDeposit` the `quote_deposit_amount` that delivers it. The price the deposit seeds must also lie within 10 bps of the
bootstrap price (`FIRST_DEPOSIT_PRICE_TOLERANCE_BPS`): one atom is a large
share of a dust deposit's cost, and seeding far from the bootstrap price would
start a price-milestone launch market with launch-fee progress already counted. Such a
deposit fails with `InvalidSettlementPrice`, in the preview too.

The 10 bps bound means a bootstrapped first deposit must cost about 1,000
quote atoms or more. Creation admits any price in the launch range, so a
market whose whole base supply cannot buy that much (an 18-decimal base and a
6-decimal quote at 1e-6, for example) can never be seeded and has to be
recreated at another price; no funds are at risk.

A guided first deposit is sized at the oracle price: the preview takes the
base the quote cap buys, at most the base cap, and charges its rounded-up cost
in whole quote atoms. The price it seeds must lie within 1% of the oracle price
(`GUIDED_FIRST_DEPOSIT_PRICE_TOLERANCE_BPS`), or it fails with
`InvalidSettlementPrice`, in the preview too. Only that rounding moves the
seeded price, so a deposit costing 100 quote atoms or more always passes; a
dust deposit's single atom could otherwise seed the market about 1e8 times the
oracle price. A guided market whose whole base supply
(`u64::MAX` atoms) costs less than about one quote atom at the oracle price
cannot be seeded until that price rises: a base eight or more decimals above
the quote at a low price, for example 18/6 below 5.4e-8 or 9/0 below 5.4e-11.
The deposit reverts and no funds are at risk.

## Asset and feed verification

Market creators may choose any supported assets and Pyth feeds. Review issuer
controls for both assets, including any permanent delegate with authority to
move or burn vault tokens. The table below describes the powers users accept.
The SDK returns these controls in `fetchTransferFeeNotices`.

A verified Pyth listing requires an independent catalog entry for the exact
ordered base and quote mint addresses and the matching direct feed ID or
ordered pair of ratio feed IDs. Call `assertPythMarketBinding` on the current
market policy. Missing entries and mismatches must remain unverified. The
program authenticates the configured Pyth reports. The listing service
maintains the mapping to SPL mints.

## Token-2022 asset extensions

Asset mints may use exactly the extensions in `SUPPORTED_ASSET_EXTENSIONS`
(`token.rs`); any other mint extension is rejected. Each is admitted with a
stated trust assumption:

| Extension | Trust assumption |
| --- | --- |
| `TransferFeeConfig` | The fee authority may change the rate; see transfer-fee collateral below. |
| `MetadataPointer`, `TokenMetadata`, `GroupPointer`, `TokenGroup`, `GroupMemberPointer`, `TokenGroupMember` | Descriptive only. Dusk never reads them as an authorization or collateral-value signal. |
| `InterestBearingConfig`, `ScaledUiAmount` | Display only; raw atoms are unchanged (below). |
| `MintCloseAuthority` | A mint can only be closed at zero supply, which cannot happen while Dusk holds reserves of it. |
| `ConfidentialTransferMint` | Dusk vaults hold only public balances; confidential balances are never credited. |
| `PermanentDelegate` | Issuer custody power: the delegate can move or burn tokens out of any Dusk vault. |
| `Pausable` | Issuer availability power: a pause blocks every transfer that touches the mint. |
| `DefaultAccountState` | Issuer availability power: new token accounts may start frozen until thawed. |
| `TransferHook` | Admitted only with no hook program set. The mint is re-validated on every instruction that uses it, so if its authority later sets a program, those instructions fail until it is cleared again. |

A live mint authority can increase supply. An issuer can dilute the asset
or mint collateral and borrow against it. Participants in that market bear
the issuer risk. Review mint and freeze authorities, default freeze state, permanent delegate,
pause state and authority, and transfer-hook settings for both assets.

The issuer-control extensions (`PermanentDelegate`, `Pausable`,
`DefaultAccountState`, a hook authority) and an issuer freeze authority are the
same kind of risk and are accepted on the same terms. That matches v1's policy
for underlying assets (including USDC). The issuer can freeze, pause, seize from
or block a protocol reserve or collateral vault after market
creation, blocking transfers, withdrawals, repayments, or liquidations that
touch it, or removing its balance. Market creation does not certify that an
issuer will keep its assets transferable. SPL Token/Token-2022 checks continue
to enforce those controls; Dusk cannot override them. This is accepted issuer
counterparty risk, not a remediated protocol guarantee. LP receipt mints still
require no freeze authority.

Interest-bearing and scaled-UI extensions change the token program's displayed
amounts, not raw balances or supply. Dusk settles, prices, and measures risk in
raw atoms normalized by the mint's fixed decimals. Changing an interest rate or
UI multiplier does not rebase reserves, debt, collateral, LP shares, or existing
price limits. Clients must convert between raw amounts and the token program's
current UI representation at their input/display boundary, including when
showing prices; a UI multiplier is not additional collateral or earned Dusk
yield. See the [SDK amount guidance](../../packages/dusk-sdk/README.md#token-amounts-and-ui-extensions).

Transfer-fee mints are supported as leverage collateral, including when the fee
authority can change the rate. Borrow capacity uses the collateral expected to
reach reserves on unwind at the current fee; liquidation measures the actual
reserve credit. Auction payment remains excluded for transfer-fee mints.
LP receipt mints keep a separate, narrower policy: only `MetadataPointer`, `TokenMetadata`,
and the mandatory immutable Dusk `TransferHook` are allowed. A `MetadataPointer` must
leave its authority unset or set to the market, and point nowhere or at the mint
itself. A `TokenMetadata` extension must leave its update authority unset or set to
the market, so no outside key can rename a receipt after the market issues it.
The SDK's LP mint builders add only the transfer hook; display metadata lives in
the Metaplex account the program creates with the market as update authority.
