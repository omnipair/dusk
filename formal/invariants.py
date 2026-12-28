"""Names of the partial mathematical results corresponding to the agreed claims.
Checking theorem names prevents stale references. It does not certify a claim's scope.
"""
from source import lean_names

CLAIMS = {
    "000.1": ("Integrity.liquidation", "Integrity.single"),
    "000.2": ("Integrity.keep_bounds", "Integrity.ray_bound"),
    "000.3": ("Integrity.no_growth", "Integrity.both_quotes", "Integrity.gross_atoms", "Fees.pathFee_split",
              "Integrity.Cases.flash_fee", "Integrity.Cases.charge_floor_bound"),
    "000.4": ("Integrity.scale_bound", "Ownership.scale_price", "Survivor.active_bounds", "ShareMove.scaled_clip"),
    "000.5": ("Integrity.accounting_read", "Observed.Ceiling.checkpoint_loss", "Clamps.shapeRecord_eq",
              "Clamps.shapeRecord_dust"),
    "000.6": ("Integrity.trace_integrity", "Integrity.observed_integrity"),
    "001": ("Interest.Side.identity", "Hedge.inventory_conserved", "Terminal.Loss.conserved"),
    "002": ("Debt.principal_le_debt", "Debt.position_reduction_near", "Debt.reduction_split", "Rate.cut_accrual_eq"),
    "003": ("Growth.accrue_split", "Growth.funded", "Revenue.swapFee_conserved", "Rounding.sureSenior_le",
            "TradeRounding.atoms_both", "TradeRounding.pair_covered", "TradeRounding.disjoint", "TradeRounding.direct_burn"),
    "004": ("Shares.Capital.absorb_sequence", "Shares.Capital.absorb_senior", "Junior.creditLoss_senior"),
    "005": ("Native.no_free_move", "Oracle.Stored.market_no_free_output"),
    "006": ("Deposit.carve_priced", "Ownership.adjust_value", "Ownership.rate_bounds", "ShareMove.prefix_iff",
            "ShareMove.mint_iff", "ShareMove.book_spread", "ShareMove.preview_payout",
            "ExecutionBounds.deposit_iff", "ExecutionBounds.withdrawal_iff", "ExecutionBounds.senior_supply",
            "ExecutionBounds.quote_after_prefix", "ExecutionBounds.fallback_rate", "ExecutionBounds.book_at_mark",
            "ExecutionBounds.no_funding"),
    "007": ("Bucket.sideLimit_bounds", "Bucket.capacity_le_of_depth_le", "Bucket.funding_rate",
            "Bucket.rebase_bounds", "Bucket.checkpoint_bound", "Bucket.borrowed_le",
            "InstalledHedge.joint", "InstalledHedge.booked", "InstalledHedge.static_preserved",
            "InstalledHedge.holder_bound", "InstalledHedge.dust_from_floor", "InstalledHedge.shared_dust",
            "InstalledHedge.conditional_match", "InstalledHedge.nearest_bracket",
            "InstalledHedge.outside_claim", "InstalledHedge.gap_numerator", "InstalledHedge.gain_bound",
            "InstalledHedge.ordinary_axis", "InstalledHedge.depth_limit",
            "EntryCheck.repeat_safe", "EntryCheck.exact_protection", "EntryCheck.cash_split", "EntryCheck.upper_ok",
            "EntryCheck.live_iff", "EntryCheck.new_iff", "EntryCheck.receipt_cutoff", "EntryCheck.conservative_live",
            "Retry.cash_retry", "Retry.inventory_retry", "Retry.empty_exact",
            "Settlement.outside_with_forfeiture", "Settlement.unfunded_cases",
            "Settlement.retained_components", "Settlement.funded_allocation", "Settlement.split_credit", "Settlement.shortfall_change",
            "Settlement.Start.reserves_accounts", "Ownership.funding_bounds", "Survivor.rebuild_iff",
            "VaultRounding.nav_conservative", "VaultRounding.nav_precision", "VaultRounding.nav_subatom",
            "VaultRounding.flashClaim_bounds", "VaultRounding.carry_exact",
            "InstalledHedge.converted_gap", "InstalledHedge.recognized_raw",
            "VaultRounding.recognized_step", "FrozenBand.accepts_iff", "ShareMove.allowance_eq",
            "ExecutionBounds.cash_carry", "ExecutionBounds.daily_measure", "ExecutionBounds.flash_pair_bounds",
            "ExecutionBounds.frozen_inventory", "SettlementComposition.waterfall_cap", "SettlementComposition.bracket",
            "SettlementComposition.entry_from_books", "SettlementComposition.settle_either",
            "SettlementComposition.allowance_recognized", "SettlementComposition.controller_iff",
            "SettlementComposition.end_price_iff", "SettlementComposition.end_price_covered",
            "SettlementComposition.trade_pair_at_end", "SettlementComposition.end_rate_limit",
            "SwapCost.gross_dust", "SwapCost.marked_loss", "SwapCost.shortfall_bound",
            "SwapCost.current_credit", "SwapCost.gap_at_most", "SwapCost.gap_upper"),
    "008": ("Lending.borrow_safe", "Liquidation.partial_helps_iff", "Liquidation.fullClose_conserved"),
    "009": ("Limb.divRemNative_eq", "Rounding.checkedCeil_eq", "Rounding.signedPair_eq", "Rounding.retained_eq",
            "Interval.division_eq", "Interval.singleRatio_has", "Interval.singleRatio_legacy",
            "Interval.signedOne_bound", "Interval.branchDivision_eq", "Interval.ratio_caller",
            "Interval.div_checked_iff", "Interval.div_checked_has", "Interval.corners_narrow",
            "Interval.singleRatio_checked", "Interval.fast_corners", "Interval.all_refines",
            "Interval.mul_caller", "Interval.div_caller", "Interval.checked_mul_has", "Interval.quotient_bit_eq"),
    "010": ("Outflow.window_le", "Outflow.decay_near", "Outflow.share_bounds",
            "Outflow.emergency_burst", "Outflow.lane_bounds", "Outflow.policy_rate",
            "Outflow.release_eq_min", "Outflow.policy_window", "Outflow.Meter.configured_same",
            "Outflow.Meter.default_eq"),
}


def verify():
    names = lean_names()
    if set(CLAIMS) != ({f"000.{n}" for n in range(1,7)} | {f"{n:03}" for n in range(1,11)}):
        raise ValueError("incomplete invariant map")
    for key, refs in CLAIMS.items():
        for ref in refs:
            if names.get("Dusk." + ref) != "theorem":
                raise ValueError(f"FV-{key} missing theorem {ref}")
    return {"FV-"+k:["Dusk."+v for v in refs] for k, refs in CLAIMS.items()}


if __name__ == "__main__":
    for key, refs in verify().items():
        print(key, *refs)
