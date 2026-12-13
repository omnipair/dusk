use super::*;

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct CreateLeverageEntryOrderArgs {
    pub order_id: u64,
    pub position_id: Pubkey,
    pub debt_asset: u8,
    /// Gross amount transferred into escrow. The order records the measured
    /// net credit so Token-2022 transfer fees cannot underfund execution.
    pub deposit_amount: u64,
    /// Additional gross fee funding, transferred separately so margin and bounty stay intact.
    pub protocol_fee_deposit_amount: u64,
    pub min_margin_amount: u64,
    pub executor_bounty: u64,
    pub multiplier_bps: u64,
    /// Conservative all-in Quote-per-Base execution limit, at Dusk's `PRICE_SCALE`.
    pub limit_price_e18: u128,
    pub min_collateral_out: u64,
    pub expiry_unix_timestamp: i64,
    pub referrer: Option<Pubkey>,
    /// Owner-signed minimum net refund on execution. A permissionless
    /// executor can only raise it, never lower it.
    pub min_owner_refund_out: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct LeverageEntryOrderIdArgs {
    pub order_id: u64,
    /// Minimum amount actually credited to the owner. On cancel this is the
    /// owner's bound; zero keeps cancellation available when transfer fees
    /// consume escrow. On execution it can only tighten the minimum stored
    /// at creation.
    pub min_owner_refund_out: u64,
}

/// Whether a delegated entry can execute at some time no later than its
/// expiry. Execution needs trading to have started, and OpenLeverage rejects
/// the executor's CPI while the launch buy-size limiter protects the asset
/// the order buys. An order whose whole life falls before the start or
/// inside that window could never fill, so creation refuses it.
pub(crate) fn entry_order_executable_before_expiry(
    config: &dusk::state::MarketConfig,
    debt_asset: MarketAsset,
    expiry_unix_timestamp: i64,
) -> bool {
    expiry_unix_timestamp >= config.start_time
        && !config.launch_rate_limit_active_for_swap(debt_asset, expiry_unix_timestamp)
}

pub(crate) fn leverage_entry_funding_vault_address(
    order: Pubkey,
    debt_mint: Pubkey,
    token_program: Pubkey,
) -> Pubkey {
    get_associated_token_address_with_program_id(&order, &debt_mint, &token_program)
}

pub(super) fn verify_opened_position(
    position: &UncheckedAccount,
    order: &LeverageEntryOrder,
) -> Result<u64> {
    require_keys_eq!(
        *position.owner,
        dusk::ID,
        LeverageDelegateError::InvalidOrder
    );
    let data = position.try_borrow_data()?;
    let mut data_slice: &[u8] = &data;
    let position = LeveragePosition::try_deserialize(&mut data_slice)
        .map_err(|_| LeverageDelegateError::InvalidOrder)?;
    require_keys_eq!(
        position.owner,
        order.owner,
        LeverageDelegateError::InvalidOrder
    );
    require_keys_eq!(
        position.market,
        order.market,
        LeverageDelegateError::InvalidOrder
    );
    require_keys_eq!(
        position.position_id,
        order.position_id,
        LeverageDelegateError::InvalidOrder
    );
    require!(
        position.debt_asset == order.debt_asset,
        LeverageDelegateError::InvalidOrder
    );
    // Dusk records the margin its reserve was credited. Moving the margin out
    // of the order vault pays a second transfer fee, so check what Dusk
    // recorded rather than what the order forwarded.
    require_gte!(
        position.margin_amount,
        order.min_margin_amount,
        LeverageDelegateError::MinimumMarginNotMet
    );
    (position.margin_amount as u128)
        .checked_add(position.debt_principal)
        .and_then(|value| u64::try_from(value).ok())
        .ok_or_else(|| error!(LeverageDelegateError::MathOverflow))
}
