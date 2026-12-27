// Kani proof harnesses for `transitions/revenue.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok, value};

fn split(buyback_auction_bps: u16) -> ProtocolAuctionSplit {
    ProtocolAuctionSplit {
        fee_auction_bps: BPS_DENOMINATOR - buyback_auction_bps,
        buyback_auction_bps,
    }
}

dusk_proof! {
    /// A protocol fee splits exactly between the two auctions and the buyback
    /// share never underflows it, whatever fraction is carried in. Fees below
    /// 2^16, any admitted split and carry.
    fn protocol_auction_split_conserves_every_atom() {
        let fee: u16 = kani::any();
        let (bps, mut carry): (u16, u16) = (kani::any(), kani::any());
        kani::assume(bps <= BPS_DENOMINATOR && carry < BPS_DENOMINATOR);
        let (fee_auction, buyback) = ok(split_protocol_auction_fee(fee.into(), &split(bps), &mut carry));
        assert!(fee_auction + buyback == u64::from(fee));
        assert!(carry < BPS_DENOMINATOR);
        kani::cover!(fee_auction > 0 && buyback > 0);
    }
}

dusk_proof! {
    /// The carried fraction loses nothing: the share paid and the new carry
    /// equal the exact share plus the old carry. Amounts below 2^10.
    fn carried_bps_share_is_exact() {
        let amount: u16 = kani::any();
        let (bps, before): (u16, u16) = (kani::any(), kani::any());
        kani::assume(amount < 1 << 10 && bps <= BPS_DENOMINATOR && before < BPS_DENOMINATOR);
        let mut after = before;
        let share = carry_bps_share(amount.into(), bps, &mut after);
        let whole = u64::from(BPS_DENOMINATOR);
        assert!(share * whole + u64::from(after) == u64::from(amount) * u64::from(bps) + u64::from(before));
    }
}

dusk_proof! {
    /// An auction settlement quote never panics, always leaves inventory
    /// behind and at least the payment in the virtual reserve, and splits the
    /// payment exactly between treasury and staking. Any stored state,
    /// purchase, clock and staking share.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn auction_settlement_conserves_the_payment() {
        let state = ProtocolAuctionState {
            accepted_mint: Pubkey::new_from_array([1; 32]),
            virtual_sold_reserve: kani::any(),
            virtual_payment_reserve: kani::any(),
            sold_rate_per_day: kani::any(),
            last_update_slot: kani::any(),
            stream_remainder: kani::any(),
            staking_remainder_bps: kani::any(),
        };
        let (sold, slot): (u64, u64) = (kani::any(), kani::any());
        if let Some(quote) = value(quote_protocol_auction_settlement(state, sold, slot, kani::any())) {
            let paid_out = u128::from(quote.treasury_amount) + u128::from(quote.staking_vault_amount);
            assert!(paid_out == quote.payment_amount.into());
            assert!(quote.next_state.virtual_sold_reserve > 0);
            assert!(quote.next_state.virtual_payment_reserve >= quote.payment_amount.into());
            assert!(quote.next_state.stream_remainder < MS_PER_DAY / TARGET_MS_PER_SLOT);
            assert!(quote.next_state.staking_remainder_bps < BPS_DENOMINATOR);
            kani::cover!(quote.treasury_amount > 0 && quote.staking_vault_amount > 0);
        }
    }
}
