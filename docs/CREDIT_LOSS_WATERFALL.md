# Junior-first credit loss waterfall

A credit loss and the funded pool it is absorbed from are valued at the
symmetric risk EMA, the price that also decides eligibility and the emergency
junior cap, not at the AMM center EMA (Nemesis R3-REV-01). Eligibility and the
cap value collateral at its own side's symmetric EMA and the loss is valued at
the base side's, so for base debt the two differ by the gap between the quote
EMA and the base EMA's reciprocal (`docs/LIQUIDATION_DECISIONS.md`,
P148-LOSS-04). It does not remove lag:
the risk EMA's half-life is also operator-set, up to 3 hours, so a long
half-life can still lag a sharp move (Nemesis R4-REV-02).

After collateral and borrower equity are recovered, residual funded credit losses
consume junior backing first. Junior can be fully wiped in one settlement; only
the remainder reduces senior backing. This applies to ordinary borrowing,
isolated leverage, and hLP funding. Unpaid interest is canceled separately and
is not converted into principal loss. Existing funded income claims retain their
own accounting.

There is no standalone insurance fund, insurance token vault, coverage percentage,
daily draw budget, funding target/taper, or donation/fortify instruction. Market
creation and liquidation builders do not derive or accept insurance accounts.
The market account uses layout 24; the parameter ABI has seven families and no
insurance update variant.

Junior entry mints receipts at the current exchange rate. None of the
liquidation fee goes to junior: it is all protocol revenue. Junior earns its
share of borrow interest, which accrues continuously, and of swap fees, which go
to the receipts outstanding at each swap. Entering junior just before a
liquidation therefore captures none of its fee (DUSK-055; Nemesis REV-01, 02, 03
and 06). A liquidation that sells collateral through the Dusk AMM still pays
junior its ordinary swap-fee share of that sale, which a just-in-time entrant can
only reach through the exit notice and fee (audit FEE-01).

Each fresh junior exit request charges a fixed **50 bps** in receipt units,
rounded up, so splitting an exit across requests or owners never lowers its
total fee. The fee never takes the last receipt: a one-receipt request pays
nothing, so every holder can still exit. Every request matures after **ten
protocol days** (4,320,000 slots), regardless of request size or queue depth.
Tickets requested in the same slot share a maturity and a two-day exercise
window. The short-notice devnet build uses 2,500 slots for notice.
Cancellation is allowed during notice and returns the remaining receipts to
junior without refunding the fee. To change the amount or restart an expired
request, cancel and submit a new nonzero request; every new request starts a
full protocol-defined notice and pays the fee on its full amount. There is no
in-place addition or renewal. Capital remains loss-bearing and earns junior
income until conversion. Senior and hLP withdrawals do not gain this fee.

A queued request also cannot convert while an hLP loss is pending: during
an open flash recovery, while an hLP vault is frozen with outstanding
funding debt, or while a vault's EMA collateral no longer covers its debt
(the terminal close would accept it). The market records restricted time using the committed symmetric prices and vault balances at accounting checkpoints and at the end of settlement. The ticket cannot open before its wall-clock notice ends. Recorded restrictions extend its expiry, including restrictions observed during notice.
`ConvertExit` itself checks the block at the current slot's EMA and oracle, so
in a quiet market it can refuse while nothing has recorded a restriction, and
the window keeps running. Any instruction that commits the current prices (a
swap, for example) records it. Accepted (Nemesis R2-REV-02): the holder can cancel
and request again. When an oracle market's report cannot be read (an outage or a wide
confidence band), `ConvertExit` judges the block at the committed marks
instead of reverting, so an outage cannot lapse the window (Nemesis R3-REV-02).
A missing or unauthenticated oracle account still reverts. A caller who passes
a stale pull-oracle update gets the same committed-mark judgment; like
R2-REV-01 below, this is accepted: junior is first-loss only until its notice
ends.

**Design assumption, not a vulnerability (Nemesis R2-REV-01).** Pending
borrower or leverage bad debt does not block conversion. A holder whose exit
window is open can convert to senior before an insolvent position is written
off, and its share of that loss falls on the remaining junior holders. Example:
junior holds 1,000 across ten holders of 100 and 200 of bad debt awaits its
write-off; a holder who converts first keeps 100, and the other nine lose about
22.2 each instead of 20. This is intended: junior capital is first-loss only
until its exit notice ends, and after conversion it is senior. The emergency
write-off needs no outside liquidity and opens as soon as a position is
insolvent at the EMA price, so the gap is short, and only holders whose two-day
window is open can use it. Do not report it as a finding.

Queued requests of a fully wiped generation are not converted. Their receipts
stay in supply until `initialize_junior` archives the generation, and
`burn_retired_junior` then burns them; their retired income claims are kept.
Converting them earlier could empty a wiped generation's supply, after which it
could no longer be archived and new junior capital would join it.

A generation that still holds capital may also roll over once it is hollow:
backing per outstanding receipt at most 0.1% of its opening value, or a receipt
price, measured against its opening, at which the whole pool could no longer
enter without passing the `u64` receipt supply (Nemesis N5-REV-01,
N120R2-HLP-01). A partial junior loss burns reserve shares
and keeps receipts, so each loss raises the receipt price, tenfold for a 90%
loss; without this rule a generation that never wiped completely could end up
unable to take new capital while keeping its full income share. The program
redeems the remaining shares through the normal reserve withdrawal formula.
Both assets must have enough cash. The claimable amounts enter the old cohort's
final swap-fee indexes before archival, preserving holders' pro-rata claims, and
the next generation starts at a fresh receipt price.

**Accepted: a hollow generation's residual leaves first-loss without the exit
notice (Nemesis N5-REV-01, decided with the user on 2026-12-11).** The residual
is paid to its holders at once rather than after the ten-day notice. In a pool
of about $1M a side with junior at 10%, three losses that each took 90% of
junior, with junior refilled between them, made the generation hollow with
about a tenth of a refill's capital left, roughly 1% of the pool. Anyone may
trigger the rollover, so it waits while a queued junior exit could not convert
either (a pending hLP loss), and while spot is more than
`settlement_divergence_bps` from the symmetric EMA, since the payout takes the
pool's current reserve mix. Pending borrower bad debt does not hold it, as it
does not hold junior exits. This is a design assumption, not a vulnerability;
do not report it.

**Accepted: the u64 rule reads the srLP supply at the rollover (Nemesis
N120-HLP-01, decided with the user on 2026-12-14; N120-HLP-02).** The rule's
threshold scales with that supply, and a deposit raises it, in the same
transaction or held from an earlier slot: a deposit of k times the pool lets a
generation qualify at about 1/(1 + k) of the loss multiple the pool alone needs,
so it rolls over without the notice sooner. srLP shares are the square root of
the two reserves in atoms, so the scale depends on decimals and price, not
dollars. At $1M a side, making a generation that lost 99% archivable takes a
deposit of about 80,000 times a SOL/USDC pool (about 2e12 shares), about 26
times a $0.0001-token/SOL pool, and about the pool's own size for two tokens
near $0.01 (about 1e17 shares, the audit's case), where the rule alone already
archives at about 99.5% lost. What leaves early is the residual of a generation
that already lost about 99%, paid to its holders at fair value; senior carries
it only if a write-off lands within the notice. A slot-start supply snapshot
would stop only the same-transaction form (Nemesis P157-01 corrected the first
estimate). The rollover also redeems the residual without first deploying a recenter bucket
that is due, so the residual's small share of that bucket stays with the LPs who
remain. Closing either needs new state or a fuller update on this path; both
are design assumptions, not vulnerabilities; do not report them.

Every generation keeps at least 1,000 permanent seed receipts
(`JUNIOR_MIN_PERMANENT_RECEIPTS`). Genesis pads a smaller creator seed with
virtual permanent receipts up to that minimum. These receipts count when
calculating opening backing per receipt. After a rollover, the first
holder entry must bring more than 1,000 senior shares; 1,000 of its receipts
are locked to the permanent seed and the holder receives the rest. A one-atom
first mover therefore cannot own a generation's whole income lane or leave
later entrants pricing against a dust receipt supply. A seed reinvestment
(`compound_junior_seed`) that opens a rolled-over generation must bring more
than 1,000 shares too, so only genesis opens padded (Nemesis N120R2-HLP-01).
Both archive rules count from the opening price, so padding alone never makes
a generation hollow.

**Accepted: a padded genesis generation caps junior's size on very large
pools (Nemesis N120R2-HLP-01).** A seed of `s` shares opens at `1,000 / s`
receipts per share, so junior can hold at most about `u64::MAX × s / 1,000`
shares before its receipts would pass `u64`; larger entries revert. Only a
first deposit under 1,000,000 shares pads, and only pools above about `1.8e16
× s` shares reach the cap, e.g. two near-$0.01 tokens at $1M a side after a
one-share seed. A partial loss that multiplies the receipt price by `f` tightens
the cap about `f` times; on a pool above that tighter cap (about `1.8e16 × s /
f` shares) such a generation cannot take the whole pool, and it is not
archivable until its loss reaches the opening-relative threshold (Nemesis
P158-02). The cap lifts at the first rollover. This is a design
assumption, not a vulnerability; do not report it.

Borrower and leverage liquidations charge a fixed **300 bps** of net debt repaid, capped by recovered
surplus so the charge cannot create additional bad debt. All of it is protocol
revenue, booked like protocol interest and held in the reserve vault outside
cash; junior receives none of it.
Neither fee is a creation setting or a governed/operator parameter. Collateral,
price/health, transfer-fee, cash-backing, and minimum-payment checks still apply.

For example, a 100-unit residual credit loss with 60 units of junior backing wipes
junior and allocates the remaining 40 units to senior. The protocol does not stop
at a fractional junior-coverage limit or postpone junior losses to a later day.
