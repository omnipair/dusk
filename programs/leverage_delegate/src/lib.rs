use anchor_lang::prelude::*;

// The program's own allocator, over the heap frame a transaction requests;
// consumers that embed the delegate keep theirs.
pub mod constants;
pub mod errors;
#[cfg(all(feature = "custom-heap", not(feature = "no-entrypoint")))]
mod heap;
pub mod instructions;
pub mod state;
pub(crate) mod token;

pub use constants::*;
pub use errors::*;
pub use instructions::*;
pub use state::*;

declare_id!("DeLeg2Ls6rAdG8z3tgt8u8XKJh3La96zVFX2GFYaRsim");

#[program]
pub mod leverage_delegate {
    use super::*;

    pub fn create_leverage_order(
        ctx: Context<CreateLeverageOrder>,
        args: CreateLeverageOrderArgs,
    ) -> Result<()> {
        CreateLeverageOrder::handle_create(ctx, args)
    }

    pub fn update_leverage_order(
        ctx: Context<UpdateLeverageOrder>,
        args: UpdateLeverageOrderArgs,
    ) -> Result<()> {
        UpdateLeverageOrder::handle_update(ctx, args)
    }

    pub fn cancel_leverage_order(
        ctx: Context<CancelLeverageOrder>,
        _args: CancelLeverageOrderArgs,
    ) -> Result<()> {
        CancelLeverageOrder::handle_cancel(ctx)
    }

    /// Closes an exit order whose position no longer exists, for anyone. Its
    /// rent returns to its owner.
    pub fn close_orphaned_leverage_order(ctx: Context<CloseOrphanedLeverageOrder>) -> Result<()> {
        CloseOrphanedLeverageOrder::handle_close(ctx)
    }

    pub fn before_take_profit(
        ctx: Context<BeforeLeverageOrder>,
        args: ExecuteOrderArgs,
    ) -> Result<()> {
        BeforeLeverageOrder::handle_before(ctx, args, ORDER_KIND_TAKE_PROFIT)
    }

    pub fn before_stop_loss(
        ctx: Context<BeforeLeverageOrder>,
        args: ExecuteOrderArgs,
    ) -> Result<()> {
        BeforeLeverageOrder::handle_before(ctx, args, ORDER_KIND_STOP_LOSS)
    }

    pub fn after_close_order<'info>(
        ctx: Context<'_, '_, '_, 'info, AfterCloseOrder<'info>>,
        args: ExecuteOrderArgs,
    ) -> Result<()> {
        AfterCloseOrder::handle_after(ctx, args)
    }

    pub fn create_leverage_entry_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CreateLeverageEntryOrder<'info>>,
        args: CreateLeverageEntryOrderArgs,
    ) -> Result<()> {
        CreateLeverageEntryOrder::handle_create(ctx, args)
    }

    pub fn cancel_leverage_entry_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CancelLeverageEntryOrder<'info>>,
        args: LeverageEntryOrderIdArgs,
    ) -> Result<()> {
        CancelLeverageEntryOrder::handle_cancel(ctx, args)
    }

    pub fn execute_leverage_entry_order<'info>(
        ctx: Context<'_, '_, '_, 'info, ExecuteLeverageEntryOrder<'info>>,
        args: LeverageEntryOrderIdArgs,
    ) -> Result<()> {
        ExecuteLeverageEntryOrder::handle_execute(ctx, args)
    }

    pub fn create_hlp_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CreateHlpOrder<'info>>,
        args: CreateHlpOrderArgs,
    ) -> Result<()> {
        CreateHlpOrder::handle_create(ctx, args)
    }

    pub fn cancel_hlp_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CancelHlpOrder<'info>>,
        args: HlpOrderIdArgs,
    ) -> Result<()> {
        CancelHlpOrder::handle_cancel(ctx, args)
    }

    pub fn execute_hlp_order<'info>(
        ctx: Context<'_, '_, '_, 'info, ExecuteHlpOrder<'info>>,
        args: HlpOrderIdArgs,
    ) -> Result<()> {
        ExecuteHlpOrder::handle_execute(ctx, args)
    }

    pub fn settle_hlp_order_yield<'info>(
        ctx: Context<'_, '_, '_, 'info, SettleHlpOrderYield<'info>>,
        args: HlpOrderIdArgs,
    ) -> Result<()> {
        SettleHlpOrderYield::handle_settle(ctx, args)
    }
    pub fn create_protection_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CreateProtectionOrder<'info>>,
        args: CreateProtectionOrderArgs,
    ) -> Result<()> {
        CreateProtectionOrder::handle(ctx, args)
    }
    pub fn fund_protection_order<'info>(
        ctx: Context<'_, '_, '_, 'info, ManageProtectionOrder<'info>>,
        args: FundProtectionOrderArgs,
    ) -> Result<()> {
        ManageProtectionOrder::fund(ctx, args)
    }
    pub fn cancel_protection_order<'info>(
        ctx: Context<'_, '_, '_, 'info, ManageProtectionOrder<'info>>,
    ) -> Result<()> {
        ManageProtectionOrder::cancel(ctx)
    }
    pub fn execute_protection_order<'info>(
        ctx: Context<'_, '_, '_, 'info, ExecuteProtectionOrder<'info>>,
        args: ExecuteProtectionOrderArgs,
    ) -> Result<()> {
        ExecuteProtectionOrder::handle(ctx, args)
    }
    /// Close a cancelled order whose LP custody is empty and whose yield
    /// accounts have nothing left to claim. Rent returns to the sponsor.
    pub fn close_protection_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CloseProtectionOrder<'info>>,
    ) -> Result<()> {
        CloseProtectionOrder::handle(ctx)
    }
    /// Current liquidation-relative health for an order's target, after interest accrual.
    /// This preview does not mutate market or position state.
    pub fn create_fee_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CreateFeeOrder<'info>>,
        rule: FeeOrderRule,
    ) -> Result<()> {
        CreateFeeOrder::handle(ctx, rule)
    }

    pub fn update_fee_order<'info>(
        ctx: Context<'_, '_, '_, 'info, UpdateFeeOrder<'info>>,
        rule: FeeOrderRule,
    ) -> Result<()> {
        UpdateFeeOrder::handle(ctx, rule)
    }

    pub fn cancel_fee_order<'info>(
        ctx: Context<'_, '_, '_, 'info, CancelFeeOrder<'info>>,
    ) -> Result<()> {
        CancelFeeOrder::handle(ctx)
    }

    pub fn execute_fee_order<'info>(
        ctx: Context<'_, '_, '_, 'info, ExecuteFeeOrder<'info>>,
        args: ExecuteFeeOrderArgs,
    ) -> Result<()> {
        ExecuteFeeOrder::handle(ctx, args)
    }

    pub fn preview_protection_order(ctx: Context<PreviewProtectionOrder>) -> Result<u64> {
        PreviewProtectionOrder::handle(ctx)
    }
}
