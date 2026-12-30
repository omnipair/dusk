# Who paid for hLP depth before PR 16?

**The hedge was internal.** The old program adjusted hLP shares and indexed debt against the pool. It used no external fill. The trader's quote moved in either direction. In the base-only example the hLP holder got essentially all principal back. Ordinary LPs received less quote on redemption, and some real base was outside the historical reserve accounting. Today's checks reject that combination.

This is an offline comparison. [Results](results.csv) use whole tokens and quote per base for prices. [Raw values](raw.csv) retain native integers. No vault policy or program code changes here.

## When did both vaults rebalance?

The answer changed before PR 16. Both historical handlers considered the two vaults before pricing. The difference came after the swap.

| Revision | Post-swap behavior |
| --- | --- |
| [Before PR 14](https://github.com/omnipair/dusk/blob/a3bcf0e6/programs/omnipair-v2/src/instructions/spot/swap.rs#L357-L367) | In the same swap the handler [processed base hLP and then quote hLP](https://github.com/omnipair/dusk/blob/a3bcf0e6/programs/omnipair-v2/src/state/market/transitions/hedge.rs#L140-L167). Each step used the state left by the previous one. |
| [PR 14 change](https://github.com/omnipair/dusk/commit/d4c5b55125d08dbbb563cd9e0e4c7f8338cc48bb) through the parent of PR 16 | The handler switched to the [single-vault helper](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/state/market/transitions/hedge.rs#L162-L186). Its comment cites SBF heap limits. It preferred the input side if that vault needed a correction. |
| [Current control](../../../programs/dusk/src/transitions/liquidity/hlp/integrated.rs#L223-L233) | The integrated calculation rebuilds both active vaults' opposing debts from the same ownership basis. Ordinary reserves determine the benchmark fill. |

### Same trade, different hedge

The [pre-14 results](pre14-results.csv) and [pre-16 results](results.csv) agree on all 49 trader fills. All 36 rows with at most one active vault match in full. Row 26 sells 100,000 base with 250,000 in each hLP vault and no accrued interest. Each price below is quote per base.

| Measurement | Both corrected before PR 14 | One corrected before PR 16 |
| --- | ---: | ---: |
| Trader output in quote | 93,488.13 | 93,488.13 |
| Spot just after swap | 0.879271 | 0.879271 |
| Base hLP residual in quote | −0.000102 | −0.000102 |
| Quote hLP residual in base | −0.000048 | +8,857.568650 |
| Quote hLP redeems first, quote payout | 250,000.00 | 249,947.95 |
| Quote hLP redeems second, quote payout | 246,823.97 | 246,739.67 |

Rebalancing both largely removed the immediate opposite-asset exposure. It still left a **3,176.03 quote difference** in the early handler's quote hLP redemption depending on exit order. After both exits the early price fell to 0.839498 with base first or 0.836318 with quote first. An almost perfectly hedged snapshot did not guarantee that both depositors could redeem at that snapshot's values.

The current reserve reconciliation rejected both translations of the pre-14 endpoint in all 33 active, zero-interest cases, as it did for pre-16. For row 26 the same-price alternative below needs the same explicit changes in vault ownership under either revision. The base-only case below has no second vault to match against.

## A 100,000 base sale

Start with 1M of each token belonging to ordinary LPs, price 1, and another 500k base deposited into base hLP. The swap fee is 300 base and curve input is 99,700. There is no accrued interest in this example. Row 2 compares the same trade across pricing and settlement choices.

| Path | Trader receives in quote | Post-swap price | Base hLP full withdrawal, before yield |
| --- | ---: | ---: | ---: |
| Current ordinary pricing | 90,661.09 | 0.826897 | — |
| Passive 1.5M per side, pricing reference only | 93,486.28 | — | — |
| Actual pre-16 math | 93,424.55 | 0.878075 | 500,000.000200 |
| Same old fill, explicit hLP charge under current settlement | 93,424.55 | 0.821879 | 496,647.850792 |

1. **Trader.** The pre-solve reduced the 1.5M on each live side to 1,484,264.16. The trader gave up 61.73 quote against the passive reference and still received 2,763.46 more than on today's ordinary curve. The 61.73 is a difference in execution. It never entered a separate hedge account.
2. **Base hLP.** After rebalancing, the vault held claims on 500,000.000351 base and 439,037.589284 quote, with 439,037.589416 quote debt. Its residual was −0.000132 quote. Its marked NAV was 500,000.000201 base. Swap yield accrues separately. Its eligible share of the 300 base fee was approximately 97.88 base before index rounding.
3. **Ordinary LPs.** After full hLP exit, redeeming the old ordinary yLP shares returned 1,067,171.33 base and 906,575.45 quote. The no-hLP control returned 1,099,700 base and 909,338.91 quote. That is 32,528.67 less base and 2,763.46 less quote. The ordinary share class was called yLP at this revision. Today's corresponding class is srLP.
4. **Custody.** The 32,528.67 base was still physically implied by deposits and transfers, outside the old recorded cash balance. It was neither a payment to the trader nor a second hedge charge. Even assigning all of it to ordinary LPs leaves the 2,763.46 quote difference and an ordinary reserve product 0.304% below its starting value, up to rounding. Compare the [PR accounting record](https://github.com/omnipair/dusk/blob/cc6956e7/programs/dusk/AUDIT_STATUS.md#L47-L48).

The old price also moved from **0.878075 to 0.849513** on the hLP withdrawal alone. Today's hypothetical hLP-funded settlement kept its own closing price through both withdrawal orders, within one part per billion in these cases. Its initial swap already moved that price further than ordinary execution. Matching a better fill and reducing the movement in spot are separate objectives.

## What can settle internally today?

We passed the historical fill and ordinary share balances into the [current transition](../../../programs/dusk/src/transitions/liquidity/hlp/engine.rs#L1669-L1717) twice, once retaining the starting hLP equity and once using the historical end NAV. **Both attempts failed token reconciliation in all 33 active, zero-interest scenarios.** The old ordinary balances were the live reserves multiplied by the ordinary fraction of outstanding shares, rounded up to whole atoms. The old and new ledgers use different representations, so this is a translation of the endpoint.

For a second experiment, keep the fill and ordinary constant product. Use the current fee and assign the token differences explicitly to hLP. For base input, let R be 1M per side, x the input after fees and Y the actual old output. The remaining ordinary tokens before any hLP contribution are (R+x, R−Y).

- **Only base hLP** can pay base. Leave the ordinary quote balance at R−Y. The base required from hLP is `ceil(R² / (R−Y)) − (R+x)` in atoms. For row 2 it is **3,352.149207 base**, 67.04 bp of the initial vault, before fee income. There is no external trade. The vault surrenders principal to the ordinary pool.
- **Only quote hLP** can pay quote. Leave the ordinary base balance at R+x. Row 14 pays the trader 93,549.47, which is **63.20 above** passive execution. The alternative uses 2,888.38 quote of hLP principal, leaving price at 0.826897.
- **Both vaults** allow two inventory changes. Use the old ordinary base balance and solve for quote at the original product. In row 26 the base vault **gains 33,254.46 base** and the quote vault **loses 31,182.52 quote**. At 0.879271 that is a net cost of about 1,942.85 quote, with a large transfer between different depositors. This allocation illustrates the cost of retaining the old price. It is not a recommendation to pool vault losses.

All 33 explicitly allocated alternatives settled in the current state tests. Each verified custody, market invariants, zero stored residual exposure and the ordinary product subject to atom rounding. Full hLP withdrawals in both orders matched the assigned equity within four atoms and each other within one atom. The harness supplies a hypothetical quote, reconstructed ownership plan and matching curve cache to the real finalizer. The production quoting path does not offer these trades. No permission to debit principal or transfer value between vaults is assumed.

At **167,000 base input** in row 4 the old fill was 149,607.09 versus 142,733.94 today. Matching it in the base-only experiment costs 9,428.02 base before fees. A 9 bp allowance on all 500k is only 450 base. Historical pricing never applied the age slider in the [decision model](../README.md#ordinary-deposits-and-age).

## Funding and exit order

- **Funding is a separate ledger.** Row 3 applies a 1% increase to the borrow index before row 2's trade. This is a discrete stress, with no assumed annual rate. The base vault started the swap with 5,000 quote accrued and a NAV of 495,000 base. The old path paid 704.603450 quote, leaving 4,295.396550 in indexed debt over principal. It paid the trader 18.783606 less quote than row 2. Today's control settled 5,000 quote. The trading adjustment did not pass the full interest charge through to the trader.
- **Two active vaults.** In row 26 each vault starts with 250k. The historical spot handler considered both before quoting and corrected at most one after execution, prioritizing the input vault. The quote vault retained 8,857.57 base of exposure. Its full historical withdrawal paid 246,739.67 quote if base hLP left first and 249,947.95 if quote hLP left first. A near-flat NAV alone cannot establish the final distribution.

## Reproduce

The [runner](replay.py) exports two local Git snapshots per run to disposable directories. It pairs the [first parent of PR 16](https://github.com/omnipair/dusk/commit/0603d71ab3a047c4e7ee1cf5c12ff51e796df013) or [first parent of PR 14](https://github.com/omnipair/dusk/commit/a3bcf0e625f154ea87dd3fee719691dace73a7d1) with [current control aec79de4](https://github.com/omnipair/dusk/commit/aec79de41202af1634756786db0a0a8234fb3acd). Run from the repository root with Python 3.12+, Git, Cargo and access to the locked dependencies.

```sh
python3 analysis/hlp-spot-depth/pre16/replay.py
python3 analysis/hlp-spot-depth/pre16/replay.py --pre14
python3 analysis/hlp-spot-depth/pre16/replay.py --check
python3 analysis/hlp-spot-depth/pre16/replay.py --pre14 --check
```

The first two commands compile the probes and write the CSVs. The earlier run writes [pre14-raw.csv](pre14-raw.csv) and [pre14-results.csv](pre14-results.csv). Use `--work PATH` to keep archives and logs. For WSL with a Windows-managed worktree set `REPLAY_GIT=git.exe`. The last two commands check the saved rows, arithmetic, report and agreement across versions without a build.

- [Old swap bridge](old_swap.rs) uses [the handler's pricing and settlement functions](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/instructions/spot/swap.rs#L118-L160), the original fee calculation, and its [one-vault post-swap rule](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/state/market/transitions/hedge.rs#L162-L206). [Old probe](old_test.rs) calls the actual withdrawal methods. [Current probe](current_test.rs) runs an unmodified ordinary swap control from the same starting amounts before the hypothetical settlement tests.
- The 49 cases cover both directions, five sizes, no hLP, each side alone, both sides, six index shocks and three zero-fee rows. The last two groups test funding and rounding respectively. The ten no-hLP cases matched exactly. Counterfactual allocations exclude the six index shocks and ten no-hLP controls. Modern zero-fee cases reserve two to four input atoms for rounding.
- Both mints have six decimals. No transfer fees, manager or protocol cuts, additional positions, maturity charge, external buyer or elapsed-time price changes. These are synthetic pre-funded states. The core deposit method seeds vaults directly. Real deposit capacity depends on the [separate per-side funding limit](../../../programs/dusk/src/instructions/liquidity/hlp/deposit_single_sided.rs#L267-L307). The 500k position need not be admissible as a single deposit.
- Historical custody follows the actual transfer amounts arithmetically. The tests do not execute token CPIs or the full instruction account list. They do not benchmark SBF compute, exercise multi-band curves, or prove safety over a sequence of trades.
- Raw units are mint atoms except NAV (10⁹), current and alternative prices (10¹⁸), flags, IDs and bps. Side 0 means base input. In the raw fields, x is base and y is quote. The suffix b or q identifies the target vault, so db is the base vault's quote debt. Exit order in means input vault first. Strict and marked flags use 0 for rejection and −1 for skipped. The hybrid fields describe the explicit allocation. Skipped alternatives are blank in the formatted report.
