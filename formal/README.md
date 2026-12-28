# Formal verification

Read the [operator control review](../docs/FORMAL_VERIFICATION.md#v21-operator-controls) for the current policy and proof assumptions. The hedge results in the next two paragraphs describe the earlier candidate `09ad37c7`.

The [post-settlement hedge study](../docs/FV_INSTALLED_HEDGE.md) checks both vaults after funding and quantifies the remaining trade-off with executable depth. The local program now applies the bounded adjustment on swaps and in-place rebuilds. The original two-pass search remains test-only. See `review_integrated.py` for the fresh sequence check.

Read the [updated deposit and hedge review](../docs/FV_ADMISSION.md) before using the [previous snapshot](../docs/FV_ENTRY_AND_INSTALL.md). The [latest review](../docs/FV_FINAL_REVIEW.md) closes three model obligations. Fifteen earlier entries and the [same-transaction funding comparison](../docs/FORMAL_VERIFICATION.md#hlp-daily-funding-capacity) remain open. The separate entry and installed-state checks use rational comparisons and a post-application ledger capture. The [integrated comparison](review_integrated.py) checks 5,772 repeat deposits, all 43,887 active observations and the binary used for the 231 local emulator cases. The Lean audit checked 2,564 theorems and Kani verified all 77 harnesses on the formatted local source. The older counts below remain tied to the earlier program.

See [the local rerun on `218e2c81`](../docs/VERIFICATION_RESOLUTION.md) for earlier results, owner decisions and reproduction steps.
The earlier counts below refer to the revisions stated there.
The local pass includes [share and loss bounds](lean/Dusk/Curve/Integrity.lean),
[integer proceeds](lean/Dusk/Curve/Proceeds.lean), [three arithmetic examples](lean/Dusk/Curve/ProceedsCases.lean),
[survivor routing](lean/Dusk/Accounting/Survivor.lean) and [input controls](input_controls.py).
The rerun checked 2,484 Lean theorems and 77 Kani harnesses. It compared 3,442,457 rows with no asymmetric refusals or differing outputs. Both required price comparisons pass. Two strict gross differences remain as diagnostics. The [invariant index](invariants.py) checks theorem references. The [refusal audit](refusal_audit.py) checks the 50 old outcomes and eight positive controls. The [verified charges](../programs/dusk/src/tests/transitions/price_charges.rs) and matched-net checks are mandatory. The price stage also runs [rounding boundaries](../programs/dusk/src/tests/transitions/rounding_boundaries.rs). The price stage also checks [actual share moves](../programs/dusk/src/tests/transitions/share_replay.rs). The evidence check runs [the independent settlement replay](settlement_counts.py) and requires separate executor and treasury credit checks for each mint. The [earlier review](../docs/FV_RETRY_REVIEW.md) listed 18 open entries. The observed excesses over the plan allowance stay open even when their counts match.

Proofs and checks of Dusk's arithmetic: prices, rounding, units, debt, fees and the two curves. They cover `programs/dusk` and the order program `programs/leverage_delegate`. The suite was written against commit `89e25446`, brought to the upgrade's program code at `f55fc7fd` (the same program code as `49262462` and `424cb397`) and run again on the 2.1.0 program code at `8ef241e4`; [`docs/FORMAL_VERIFICATION.md`](../docs/FORMAL_VERIFICATION.md) reports every result on that code, what is not covered, and how to reproduce it.

| Where | The question it answers | Size |
|---|---|---|
| `formal/lean/` | Is the math right for every input? | 2,285 theorems in 104 modules |
| `programs/*/src/tests/formal/` | Do the Lean models compute what the program computes? | 33 recorders |
| `programs/dusk/src/tests/kani/` | Can the Rust code itself panic or break its contract? | 77 Kani harnesses |
| `formal/z3/` | Can a value change without an error? | 355 places in 139 functions; 2,370 width claims in 85 functions |
| `formal/coverage.py` | Does anything round that none of the above covers? | 313 functions: 260 with a Lean model, 3 with Kani alone, 37 that need neither, 13 that nothing covers; 35 stated gaps (`--gaps`) |

[`CLAIMS.md`](CLAIMS.md) goes the other way: from the statements in the documentation and in source comments to the theorem behind each. [`SPEC-hlp.md`](SPEC-hlp.md) is the written hLP specification the vault models are derived from, and [`CLAIMS-hlp.md`](CLAIMS-hlp.md) lists which hLP theorems were added, restated or retired when the models were brought to the redesigned settlement.

## How the parts fit together

A Lean theorem is about a model: a function written by hand from the Rust code. So a result here rests on three things.

1. **The theorem**, for every input that meets its conditions.
2. **The recordings.** Ignored tests call the shipped functions on random and borderline inputs and write down what they return, rejections included. `lean/Differential.lean` computes every line again with the model that the theorems are about. This is testing, not proof: it shows that model and program agree on the recorded calls.
3. **The size of the integers.** Most models use integers without a limit. The program checks overflow (`overflow-checks = true` in the release profile), so it stops with an error where such a model would go on, and what it does return is what the model returns. That argument fails for operations that change a value without an error: narrowing casts, shifts, wrapping calls and saturating calls. `z3/sites.py` finds all of them in `programs/dusk`, and each has a proof or a reason.

Kani needs no model. It checks the compiled Rust, but only as far as its solver gets.

**Not covered by any of this:** account and signer checks, token transfers and the instruction handlers around the arithmetic, compute limits, whether oracle reports are true, and whether the economic design is wise. The arithmetic inside the order program's handlers and in `realized_referral_protocol` can't be called from a unit test. Those models come from reading the code, and `coverage.toml` says so.

## Running the checks

```bash
# Lean. The second line fetches Mathlib's prebuilt files; without them the first build takes hours.
cd formal/lean
lake exe cache get
lake build
lake env lean Audit.lean    # fails on a gap (`sorry`), a new axiom or native evaluation
cd ../..

# Record what the program returns, then compare it with the models. `formal` (not `formal::`)
# also selects the division, divergence and fee-order recorders, whose modules are `formal_*`.
mkdir -p target/formal && export DUSK_VECTOR_DIR=$PWD/target/formal
cargo test -p dusk -p leverage_delegate --lib formal -- --ignored
# Differential.lean has no model for the three newest recordings and counts such lines as failures;
# DifferentialNew.lean checks them (and the kinds of arithmetic.txt and outflow.txt it also models).
(cd formal/lean && lake env lean --run Differential.lean \
  $(ls "$DUSK_VECTOR_DIR"/*.txt | grep -vE '/(limb|divergence|fee_math)\.txt$'))
(cd formal/lean && lake env lean --run DifferentialNew.lean "$DUSK_VECTOR_DIR"/{limb,divergence,fee_math,arithmetic,outflow}.txt)

# Z3. Setup: pip install z3-solver
python3 formal/z3/widths.py
python3 formal/z3/sites.py

# Kani. Setup: cargo install --locked kani-verifier && cargo kani setup
scripts/kani/run_harnesses.sh

# Is everything that rounds covered, and does every theorem named here exist? `--gaps` lists what isn't.
python3 formal/coverage.py
```

- `DUSK_VECTOR_SEED` records other inputs, `DUSK_VECTOR_SCALE` more of them.
- `Differential.lean` ends with exit code 1 if anything differs. `--rejections` prints examples of what only the program rejects: there the model has no size limit, or the program checks something the model leaves out.
- The Python scripts need Python 3.11 or later. Used here: Lean and Mathlib 4.35.0, Z3 5.5.0, Kani 0.68.0 (Linux; on Windows through WSL). On Windows, keep the Lean project on a short path (Mathlib's build paths are long) and set `PYTHONUTF8=1`.

## What is proved

Names are inside the `Dusk` namespace. Every module starts with a summary of its theorems and their conditions. Read it before you quote one.

### Arithmetic: `Arithmetic/`, `Wide/`

These models have the program's integer sizes, wrapping operations and panics.

- Multiply-and-divide returns the exact floor or ceiling, or an error when that doesn't fit, and never panics (`Dusk.mulDivRem_eq`, `Dusk.mulDivCeil_eq`, `Dusk.divRemNative_eq`, `Dusk.ratioLte_eq`). These model the earlier software division. The division on `u64` limbs that replaced it is modelled step by step in `Arithmetic/Limb.lean` and `Arithmetic/LimbWide.lean`: each digit loop corrects at most twice, nothing underflows, the results are exact (`Limb.divRemNative_eq`, `Limb.divRemWide_eq`, `Limb.mulDivRem_eq`, `Limb.ratioLte_eq`), and the new models equal the earlier ones on every input (`Limb.divRemNative_eq_old`, `Limb.mulDivRem_eq_old`), so every theorem stated over the earlier models holds for the new code.
- The square root is the exact floor root of every `u128` (`Dusk.isqrt_eq`).
- The hand-written 512-bit product, quotient and root of the curve are exact on every branch, also on those that random tests practically never reach (`Dusk.mulU512_eq`, `Dusk.divFloorU512_eq`, `Dusk.sqrtFloorU512_eq`).
- Every price, value and amount is one exact floor or ceiling (`Price.price_eq`, `Price.sqrt_eq`). Selling and buying back a value never gains (`Price.value_amount_le`).
- The decay factor of the averages lies between zero and one and is never below the exact exponential, rounded down (`Risk.decay_bounds`). A price average stays between its old value and the new price (`Risk.priceEma_between`).
- Formulas typed by token, scale and time (`Units.lean`): one that mixes them doesn't compile.

### The native curve: `Curve/`

- **Fitting.** The solver returns the largest whole scale whose curve the reserves reach, with no error at all (`Quadratic.rootFloor_sound`, `Quadratic.rootFloor_complete`).
- **Quotes.** Each segment rounds for the pool by less than one unit, and five segments always suffice (`Dusk.cpmmOut_rounding`, `Dusk.cpmmIn_rounding`, `Directed.loop_fuel`).
- **Swaps can't drain the pool.** Over any number of swaps of any size in either direction, the scale of the curve falls by at most a fixed amount for each swap and each new fit, and at the price the pool started from its reserves keep their value up to the same rounding (`Native.History.scale_kept`, `Native.History.value_kept`). For the README's example shape at a price of 1 with a million tokens a side, the first swap costs at most 117 units of 10^-12 tokens (`Curve/Example.lean`).
- **Fees that stay in the pool** (compounding) are no longer in the program; `Native.Compounded`, which bounded them, describes no shipped path any more.
- **The divergence fee's search** (`Curve/Divergence.lean`): the capped outward displacement is the largest whose rate is within the cap, found in at most 48 halvings, without a panic (`Divergence.cappedOutward_spec`, `Divergence.search_spec`).
- **Moving the center** never lowers the recorded depth behind a share, and up to rounding it costs nothing at the prices it leads to (`Center.State.advance_kept`, `Native.Life.value_kept`). A price that comes back finds a curve that is worth less there: the known cost of a pool that follows its price.
- **Changing the shape.** Every step between two valid shapes is a valid shape, except for an amplification of exactly 1 + 10^-9 with a fade (`Native.candidate_some`).
- **Depth refill** can't be farmed: at the price the pool started from, whoever trades pays at least what the refill returns, up to rounding (`Refill.Traded.trader_pays`, `Refill.Traded.lp_kept`).
- **Emergency settlement.** A sale on the reference curve pays at most the health mark, up to rounding (`Native.reference_sells_base`, `Native.reference_sells_quote`), and at one price a thinner curve never pays more (`Shape.Valid.deeper_pays_quote`, `Shape.Valid.deeper_pays_base`).
- **The curve accepts itself.** The price comparisons at the ends of the bands never refuse a curve that the solver built (`Native.rebuild_valid`), and the ends stay apart for every admitted shape and price (`Native.Parameters.bounds_apart`). A pool that holds only dust can still be refused by the other checks.

### The oracle-guided curve: `Interval/`, `Oracle/`

- Every interval operation contains the real result, logarithm, exponential and root included (`Interval.ln_has`, `Interval.exp_has`, `Interval.sqrt_has`).
- **No sequence of accepted swaps takes a reserve out for free** (`Oracle.Stored.market_no_free_output`). It starts from the market's integer parameters and holds for whatever outputs the solver tries.
- The marks read off the curve enclose its exact price (`Oracle.Stored.priceBounds_has`), and the point it computes for a price never holds more than the exact one (`Oracle.Stored.pointAt_level`).
- If the true prices are inside the reports' own bands, the price made from them is off by at most the confidence stored with it (`Feed.observe_covers`).

### Debt, interest and rates: `Accounting/`

- **Debt shares.** A loan never owes less than was borrowed, positions together never owe more than the pool counts, and splitting a repayment changes nothing (`Debt.le_ofShares_toShares`, `Debt.sum_ofShares_le`, `Debt.reduction_split`).
- **Interest ledger.** Every split is exact (`Interest.split_exact`). Accrual, netting and claims leave the LPs' principal unchanged, and a settlement lowers it by exactly the loss it reports (`Interest.Side.creditPublic_curve`, `Interest.Side.net_curve`, `Interest.Side.claim_curve`, `Interest.Side.settlePublic_curve`). When the last debt leaves, the protocol's part drains to zero (`Interest.shares_drain`).
- **Accrual always completes** from every valid state and leaves a valid one (`Accrual.step_total`). Accruing in every slot of a year leaves the rate within 8 parts in 10^8 of its exact path (`Rate.path_year`).
- **Fee growth.** Holders together never receive more than was funded, fractions of an atom carried over from earlier payments included (`Growth.funded`).
- **Swap fees** take at most half of the input, so something always reaches the curve, and each part stays within its cap (`Fees.components_le`).
- **Protocol income.** An auction never lowers the product of its virtual reserves (`Revenue.sale_product`), and a referral partner is paid exactly the share that the referred debt earned, less what is carried (`Referral.life_exact`).
- **Launch fees.** No swap pays less than the normal base fee or more than the launch settings allow (`Launch.Limits.fee_bounds`).

### Positions: `Accounting/`

- **Borrowing.** Debt within the limit isn't liquidatable at the same reading of the prices, whether it comes from a loan or a withdrawal (`Lending.borrow_safe`, `Lending.withdraw_safe`). All collateral of loans opened at one reading, sold at once on the shadow curve, pays all their debt (`Lending.Book.covered`).
- **Liquidation.** A position that is eligible has a partial fill that helps it or an open full close (`Liquidation.always_liquidatable`). A buyer who pays the quoted amount isn't refused by the settlement's arithmetic (`Liquidation.Quote.settle_covered`).
- **Leverage.** No step changes the difference between reserves and cash plus debt, except a write-off (`Leverage.run_kept`). Closes and liquidations pass the kernel once the reserves can pay the sale (`Leverage.close_isSome`, `Leverage.liquidate_isSome`). Opening, reducing or closing a position leaves the pool what a plain swap would, but for at most one unit booked as interest (`Trade.run_plain`), and rounding can't make the interest ledger refuse it (`Trade.settled_isSome`). Every atom of the settlement rounding a trade pays is booked once, in fee custody, and every vault leftover once, as its holders' interest (`Trade.run_rounding`, `Trade.run_leftover`, `Trade.run_accounts`).
- **Limits.** At the default 24-hour refill the outflow breaker lets out at most `cap · (1 + T / day)` over any time `T`, for the largest cap in force (`Outflow.window_le`), and the daily bucket bounds net usage by twice the last limit when weighted drain is at most one day at that limit (`Bucket.day_le`). This does not constrain the market inputs that set the limit. The program's own decay factor, with its wrapping multiplications, equals the model and is within 115 billionths of the exact one (`Clamps.decayNad_eq`, `Clamps.decayNad_near`).
- **Orders.** Payouts conserve every atom, nobody but the owner gets more than the published fees, and a protection order can run before a liquidation can (`Orders.payout_conserved`, `Orders.payout_fees`, `Orders.trigger_first`).
- **Fee orders** (`Accounting/FeeOrder.lean`, the order program's `fee/math.rs`): every value is a single exact floor or an error on the stated overflow (`FeeOrder.mulDivFloor_eq`, `FeeOrder.quoteValue_eq`, `FeeOrder.baseValue_eq`), the rebalancing sale never sells more than is held and lands within one atom of the exact solution (`FeeOrder.base_residual`, `FeeOrder.quote_residual`), the proportional srLP amount is at most what Dusk mints (`FeeOrder.proportionalSrlp_le_dusk`), and the twelve-unit swap allowance covers the fee, both vaults' settlement rounding and the output floor at every price (`FeeOrder.allowance_twelve`), where eight did not (`FeeOrder.allowance_short`).
- **Clamps** (`Accounting/Clamps.lean`): the saturating steps that Z3 covers only by a written reason are modelled line by line and shown not to saturate on an accepted operation, or to err only on the safe side (`Clamps.splitSurcharge_spec`, `Clamps.amountIn_eq`, `Clamps.refillStep_spec`, `Clamps.checkpoint_spec`).

### LP shares and the hedged vaults: `Accounting/`

- **Deposits and withdrawals** never lower the reserve behind a share (`Deposit.Moves.kept`).
- **Junior tranche.** Entering and leaving again returns at most what went in (`Shares.Pool.enter_exit`). While junior survives, no number of losses burns a senior share or costs senior more than one share in rounding (`Shares.Capital.absorb_senior`, `Shares.Capital.absorb_sequence`).
- **The hedge.** With both hedges the pool prices exactly at the ordinary reserves (`Hedge.Book.point_eq`). A rebuild keeps each active vault's equity whole at the price the trade ends at: the whole srLP shares less the debt, plus the leftover, are worth the equity to within one market unit (`Settlement.Input.settle_accounts`). The debt is the largest whole debt within the vault's claim, at most one debt step below it (`Settlement.within_le`, `Settlement.within_ge`, `Settlement.Input.settle_claim_le`, `Settlement.Input.settle_debt_le`). The part of a share a vault can't hold goes to its holders in whole atoms, and less than one atom and one unit stays in the pool (`Settlement.leftover_lt`, `Settlement.outside_lt`); every reserve atom is counted once (`Settlement.Start.reserves_accounts`). See [`SPEC-hlp.md`](SPEC-hlp.md).
- **Vault entries and exits.** New receipts never lower the value of old ones, nor the holders' total with the waiting fees (`Entry.holders_keep`, `Entry.holders_keep_total`). An entrant's receipts are worth at most what it paid, and one receipt more would be worth more than what its entry added (`Entry.entrant_total`, `Entry.entrant_ge`). An exit exchanges its part of its vault's residual at the mark where the pool has an ordinary book, and those who stay keep at least their part at any price between the mark's bounds (`Exit.settleMark_kept`); without a book it sells on the curve, which costs them at most the curve rounding of one swap at the pool's own price (`Exit.exit_kept`), and a borrowed surplus too small to buy anything sells for nothing (`Exit.sell`).
- **Recovery, rescue, closing for good.** The bonus is never more than the vault's equity (`Recovery.bonus_le`). The rescue quote meets every rule of its documentation (`Recovery.Rescue.quote_spec`), and a payment is credited at no more than its worth at the reference (`Recovery.Rescue.value_le`). A rescue then keeps everyone else's worth at the reference price, but for the difference between the vault's live equity and the equity its quote judged (`Hedge.rescue_fair`), and keeps the priced point on its ray to within one unit (`Hedge.rescue_keeps_point`). A full rescue close pays at least 95% of the collateral's reference value (`Recovery.terminalQuote_pays`), and a gap within the write-off exemption and the rounding allowance earns it no discount (`Recovery.terminalQuote_within`). A close pays out no more than the claims, the held interest and the loss it books (`Terminal.Close.conserved`).

## Conditions to know before you quote a result

- **Swaps can't drain the pool** (`Native.History`): the native curve with one center and one shape (`Native.Life` covers moves of the center). The pool must be large against the rounding (`Deep`). The bound grows with extreme prices and with thin tails. In a pool with vaults, the settlement may leave the ordinary reserves a few atoms short; the parameter `η` carries that.
- **No free output** (`Oracle.Stored.market_no_free_output`): the same center and the same report throughout. A run counts only if every certificate passes four checks: no band was dropped, the price is within 2^92 of the center, every fresh cell is at least two units wide, and its clamp test is conclusive. Those are checks of the model (`Oracle/Check.lean`). The comparison counts the recorded calls that fail one. The program doesn't make them.
- **Hedge settlement:** at the price the trade ends at. Whether the settlement rounding a trade pays (valued at its start price or the EMA) covers what a rebuild leaves in the pool after a large move is not proved (`SPEC-hlp.md`, open point S-3), and an entry's own rebuild can credit the entrant slightly less than its backing (finding H-1 there).
- **Leverage and whole trades:** the swap's quote and the vaults' plan are taken as given. The kernel's acceptance says nothing about rebuilding the pool after a write-off.
- **Lending:** one reading of prices and depth, collateral worth at least 24 atoms of debt. `Lending.Book.covered` is about positions that don't borrow twice.
- **Emergency sales:** the average depth has to be large against the rounding (`Native.Frame.Ample`).
- **Vault exits, refills and the center:** up to the curve rounding, and at the price that each theorem names.
- **Borrow rate:** `Rate.path_year` holds the reading of risk fixed.
- **Orders:** an unchanged transfer fee for funded entries, and a debt of at least as many atoms as the collateral factor has basis points for the trigger.

**Kani.** 50 of the 77 harnesses cover the full range of their types or every valid state, 27 only narrow operands. 40 replace a function that the solver can't handle by a contract, that is, by any result that its specification allows; they prove the caller. That the division primitives meet their contracts is proved twice over: in Lean (`Dusk.mulDivRem_contract`, `Dusk.divRemNative_contract`, and for the limb division `Limb.divRemNative_eq`, `Limb.mulDivRem_eq`), and in Z3 for the shipped `div_rem_u64`, `div_rem_digit` and `div_rem_native` over the full `u128` domain (`formal/z3/widths.py`). A comment at each of the other contracts says what stands behind it, and every harness states its range.

## When the program changes

1. `python3 formal/coverage.py` and `python3 formal/z3/sites.py` name every function whose code changed, every new one, and every one without an entry. In `coverage.toml`, cite a theorem or harness only where it covers the function's current code; write what nothing covers in `gap`.
2. Read the change, correct the model, and run the recordings and the comparison again. A proof that no longer fits its model fails to compile.
3. Store the new fingerprints with `--record`. `coverage.py --measure` also measures again how much of each function's rounding the recorders run; it needs `rustup component add llvm-tools`.
