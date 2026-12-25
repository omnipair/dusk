use crate::state::*;

impl Market {
    /// Copy this market into `scratch`. A kept copy is refreshed field by field
    /// so its boxes are reused: SBF's bump heap never reclaims a dropped one.
    #[inline(never)]
    pub(crate) fn liquidation_scratch<'s>(&self, scratch: &'s mut Option<Box<Market>>) -> &'s mut Market {
        let kept = scratch.is_some();
        let copy = scratch.get_or_insert_with(|| Box::new(self.clone()));
        if kept {
            // Destructure every field so a new one cannot be left stale.
            let Market {
                oracle,
                version,
                srlp_mint,
                base_side,
                quote_side,
                config,
                amm,
                debt,
                tranches,
                junior_exit_config,
                tranche_policy,
                junior_mint,
                base_hlp_vault,
                quote_hlp_vault,
                risk,
                params_hash,
                initial_liquidity_authority,
                operator,
                protocol_interest_markup_bps,
                parameter_revisions,
                last_marginal_observation_e18,
                curve_revision,
                risk_revision,
                last_update_slot,
                reduce_only,
                bump,
                outflow,
                hlp_funding_limit,
                oracle_ceiling_loss,
            } = self;
            copy.oracle.clone_from(oracle);
            copy.version.clone_from(version);
            copy.srlp_mint.clone_from(srlp_mint);
            copy.base_side.clone_from(base_side);
            copy.quote_side.clone_from(quote_side);
            copy.config.clone_from(config);
            copy.amm.clone_from(amm);
            copy.debt.clone_from(debt);
            copy.tranches.clone_from(tranches);
            copy.junior_exit_config.clone_from(junior_exit_config);
            copy.tranche_policy.clone_from(tranche_policy);
            copy.junior_mint.clone_from(junior_mint);
            copy.base_hlp_vault.clone_from(base_hlp_vault);
            copy.quote_hlp_vault.clone_from(quote_hlp_vault);
            copy.risk.clone_from(risk);
            copy.params_hash.clone_from(params_hash);
            copy.initial_liquidity_authority.clone_from(initial_liquidity_authority);
            copy.operator.clone_from(operator);
            copy.protocol_interest_markup_bps
                .clone_from(protocol_interest_markup_bps);
            copy.parameter_revisions.clone_from(parameter_revisions);
            copy.last_marginal_observation_e18
                .clone_from(last_marginal_observation_e18);
            copy.curve_revision.clone_from(curve_revision);
            copy.risk_revision.clone_from(risk_revision);
            copy.last_update_slot.clone_from(last_update_slot);
            copy.reduce_only.clone_from(reduce_only);
            copy.bump.clone_from(bump);
            copy.outflow.clone_from(outflow);
            copy.hlp_funding_limit.clone_from(hlp_funding_limit);
            copy.oracle_ceiling_loss.clone_from(oracle_ceiling_loss);
        }
        copy
    }
}
